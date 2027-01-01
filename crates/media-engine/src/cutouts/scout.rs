//! Что лежит под мышью. Окно говорит, на какой кадр и куда смотрит человек, и никогда не ждёт.
//!
//! Кадр разглядывают один раз, а потом на каждый вопрос ответ приходит сразу. Мышь движется быстрее ответов,
//! поэтому очереди вопросов нет: важен только последний.
use crate::{
    error::{EngineError, Result},
    facets::Study,
    looking::{Watching, answered, still_wanted},
    render::study::{StudyDirection, StudyFit, StudyReader},
    time::MediaTime,
};
use color::Profile;
use gpu::Gpu;
use neural::{
    Neural, Urgency,
    follow::{Cutout, Hint, Reading, Silhouette, StudiedPicture},
};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

/// Крупнее не нужно: сеть всё равно сжимает кадр в квадрат 1024 × 1024.
const FIT: StudyFit = StudyFit::Shortest(1024);
/// Дольше исправная видеокарта кадр не разглядывает, даже если занята другими заданиями.
const PATIENCE: Duration = Duration::from_secs(120);
/// Два ответа с такой общей частью — один и тот же предмет.
const SAME: f64 = 0.92;
/// Насколько менее уверенный ответ ещё годится, если он крупнее: щёлкают чаще по вещи целиком.
const NEARLY_AS_GOOD: f32 = 0.12;

/// Какой кадр разглядеть.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneOrder {
    pub file: PathBuf,
    pub profile: Option<Profile>,
    pub at: MediaTime,
    /// Папка сети, которая держит предмет.
    pub follower: PathBuf,
}

/// Один из предметов, на которые похож вопрос.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub silhouette: Silhouette,
    /// `None` — вопрос был ясный, и выбирать не из чего.
    pub reading: Option<Reading>,
}

/// Что известно к этому времени.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectView {
    pub study: Study,
    /// Последний вопрос, на который ответили, и предметы от маленького к большому. Пусто — предмета нет.
    pub under: Option<Answer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub hint: Hint,
    pub found: Vec<Candidate>,
    /// Номер того, что человек скорее всего имел в виду.
    pub likely: usize,
}

#[derive(Default)]
struct State {
    wanted: Option<SceneOrder>,
    hint: Option<Hint>,
    /// Кадр, о котором говорит `view`.
    known: Option<SceneOrder>,
    view: ObjectView,
    is_closed: bool,
}

impl State {
    fn is_current(&self, order: &SceneOrder) -> bool {
        !self.is_closed && self.wanted.as_ref() == Some(order)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Под замком только заказ и ответ: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct ObjectScout {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl ObjectScout {
    /// `on_change` зовётся с потока работника, когда ответ изменился.
    pub fn start(
        gpu: Gpu,
        neural: Neural,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("object-scout".into())
            .spawn(move || {
                Worker {
                    shared: known,
                    gpu,
                    neural,
                    on_change: &on_change,
                    picture: None,
                }
                .run();
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Просит разглядеть кадр. Тот же кадр ещё раз ничего не стоит, `None` освобождает память.
    pub fn look(&self, order: Option<SceneOrder>) {
        let mut state = self.shared.lock();
        if state.wanted != order {
            state.hint = None;
            state.view = ObjectView::default();
            if order.is_some() {
                state.view.study = Study::Looking { share: 0.0 };
            }
            state.wanted = order;
            self.shared.changed.notify_all();
        }
    }

    /// Спрашивает, что показано на кадре.
    pub fn ask(&self, hint: Hint) {
        let mut state = self.shared.lock();
        if state.hint != Some(hint) {
            state.hint = Some(hint);
            self.shared.changed.notify_all();
        }
    }

    pub fn view(&self) -> ObjectView {
        self.shared.lock().view.clone()
    }
}

impl Drop for ObjectScout {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток разведки предметов закончился паникой");
        }
    }
}

enum Work {
    Study(Option<SceneOrder>),
    Answer(SceneOrder, Hint),
}

struct Worker<'a> {
    shared: Arc<Shared>,
    gpu: Gpu,
    neural: Neural,
    on_change: &'a dyn Fn(),
    picture: Option<StudiedPicture>,
}

impl Worker<'_> {
    fn run(&mut self) {
        while let Some(work) = self.next() {
            match work {
                Work::Study(order) => self.study(order),
                Work::Answer(order, hint) => self.answer(&order, hint),
            }
            (self.on_change)();
        }
    }

    /// Ждёт дела. `None` — пора закрываться.
    fn next(&self) -> Option<Work> {
        let mut state = self.shared.lock();
        loop {
            if state.is_closed {
                return None;
            }
            if state.known != state.wanted {
                return Some(Work::Study(state.wanted.clone()));
            }
            let answered = state.view.under.as_ref().map(|answer| answer.hint);
            if state.view.study == Study::Ready
                && let (Some(order), Some(hint)) = (&state.wanted, state.hint)
                && answered != Some(hint)
            {
                return Some(Work::Answer(order.clone(), hint));
            }
            state = self
                .shared
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn study(&mut self, order: Option<SceneOrder>) {
        // Прежний кадр больше не нужен, а новому понадобится его память.
        self.picture = None;
        let outcome = order.as_ref().map(|order| {
            let is_wanted = |share| self.is_awaited(order, share);
            studied(&self.gpu, &self.neural, order, &is_wanted)
        });
        let mut state = self.shared.lock();
        if state.wanted != order {
            return;
        }
        state.known = order;
        state.view.study = match outcome {
            None => Study::Idle,
            Some(Ok(picture)) => {
                self.picture = Some(picture);
                Study::Ready
            }
            Some(Err(error)) => {
                eprintln!("Кадр для маски не разглядеть: {error}");
                Study::Failed(error)
            }
        };
    }

    /// Нужен ли ещё ответ об этом кадре. Заодно рассказывает окну, сколько готово.
    fn is_awaited(&self, order: &SceneOrder, ready: f32) -> bool {
        let mut state = self.shared.lock();
        if !state.is_current(order) {
            return false;
        }
        if let Study::Looking { share } = &mut state.view.study {
            *share = share.max(ready);
        }
        drop(state);
        (self.on_change)();
        true
    }

    fn answer(&self, order: &SceneOrder, hint: Hint) {
        let Some(picture) = &self.picture else {
            return;
        };
        let is_wanted = |share| self.is_awaited(order, share);
        let outcome = answer_about(picture, hint, &is_wanted);
        let mut state = self.shared.lock();
        if !state.is_current(order) {
            return;
        }
        match outcome {
            Ok(answer) => state.view.under = Some(answer),
            Err(error) => {
                eprintln!("Предмет под мышью не найден: {error}");
                state.view.study = Study::Failed(error);
            }
        }
    }
}

/// Что показано одним вопросом на одном кадре, для того, кто ждёт сам.
pub fn things_at(
    gpu: &Gpu,
    neural: &Neural,
    order: &SceneOrder,
    hint: Hint,
    is_wanted: Watching<'_>,
) -> Result<Answer> {
    let picture = studied(gpu, neural, order, is_wanted)?;
    answer_about(&picture, hint, is_wanted)
}

fn studied(
    gpu: &Gpu,
    neural: &Neural,
    order: &SceneOrder,
    is_wanted: Watching<'_>,
) -> Result<StudiedPicture> {
    still_wanted(is_wanted)?;
    let (file, direction) = (order.file.clone(), StudyDirection::Later);
    let opened = StudyReader::open(gpu.clone(), file, order.profile, direction, order.at, FIT)?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
    let frame = reader.frame(order.at)?.ok_or(EngineError::NothingToTrack)?;
    // Декодер держит свои кадры в видеопамяти, а дальше он не нужен.
    drop(reader);
    still_wanted(is_wanted)?;
    let ticket = StudiedPicture::study(
        gpu,
        neural,
        order.follower.clone(),
        Urgency::Interactive,
        frame.picture,
    );
    answered(&ticket, PATIENCE, is_wanted)
}

fn answer_about(picture: &StudiedPicture, hint: Hint, is_wanted: Watching<'_>) -> Result<Answer> {
    let ticket = picture.ask(Urgency::Interactive, hint);
    let (found, likely) = candidates(answered(&ticket, PATIENCE, is_wanted)?);
    Ok(Answer {
        hint,
        found,
        likely,
    })
}

/// Разные предметы от маленького к большому и номер самого вероятного.
fn candidates(cutouts: Vec<Cutout>) -> (Vec<Candidate>, usize) {
    let mut known: Vec<(f64, f32, Candidate)> = Vec::new();
    for cutout in cutouts.into_iter().filter(|it| it.silhouette.is_sound()) {
        let Some(extent) = cutout.silhouette.extent() else {
            continue;
        };
        let is_known = known
            .iter()
            .any(|(_, _, other)| likeness(&other.silhouette, &cutout.silhouette) > SAME);
        if !is_known {
            let candidate = Candidate {
                silhouette: cutout.silhouette,
                reading: cutout.reading,
            };
            known.push((extent.area, cutout.quality, candidate));
        }
    }
    known.sort_by(|a, b| a.0.total_cmp(&b.0));
    let best = known.iter().map(|it| it.1).fold(0.0, f32::max);
    let likely = known
        .iter()
        .rposition(|(_, quality, _)| *quality >= best - NEARLY_AS_GOOD);
    let found = known.into_iter().map(|it| it.2).collect();
    (found, likely.unwrap_or(0))
}

/// Какая часть обоих предметов общая.
fn likeness(a: &Silhouette, b: &Silhouette) -> f64 {
    let (mut common, mut any) = (0_u32, 0_u32);
    for row in 0..a.side() {
        for column in 0..a.side() {
            let (a, b) = (a.has_cell(column, row), b.has_cell(column, row));
            common += u32::from(a && b);
            any += u32::from(a || b);
        }
    }
    f64::from(common) / f64::from(any.max(1))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::test_support::{gpu, quadrants, seconds, tiny_follow_model};
    use std::time::Instant;

    const WAIT: Duration = Duration::from_secs(60);

    /// Круг радиуса `radius` клеток посреди квадрата.
    fn cutout(radius: f64, quality: f32, reading: u8) -> Cutout {
        let is_in = |x: u32, y: u32| (f64::from(x) - 32.0).hypot(f64::from(y) - 32.0) < radius;
        Cutout {
            silhouette: Silhouette::from_cells(64, is_in),
            quality,
            reading: Reading::from_number(reading),
        }
    }

    #[test]
    fn a_click_means_the_largest_thing_the_network_is_sure_of() {
        let whole = cutout(20.0, 0.86, 1);
        let part = cutout(8.0, 0.92, 2);
        let haze = cutout(30.0, 0.4, 3);
        let answers = vec![whole.clone(), part.clone(), haze];
        let (found, likely) = candidates(answers);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].silhouette, part.silhouette);
        assert_eq!(found[likely].silhouette, whole.silhouette);
        // Почти одинаковые ответы — один предмет, пустой — ни одного.
        let answers = vec![whole, cutout(20.4, 0.8, 2), cutout(0.0, 0.99, 3)];
        assert_eq!(candidates(answers).0.len(), 1);
        assert_eq!(candidates(Vec::new()), (Vec::new(), 0));
    }

    /// Весь путь: файл → кадр → сеть → ответ, а новый кадр забывает прежний.
    #[test]
    fn a_frame_of_a_file_answers_about_any_hint() {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-scout-{}", std::process::id()));
        tiny_follow_model(&folder);
        let neural = Neural::start(gpu(), || {}).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let scout = ObjectScout::start(gpu(), neural.clone(), move || {
            let _ = tell.send(());
        })
        .unwrap();
        let until = |rule: &dyn Fn(&ObjectView) -> bool| {
            let deadline = Instant::now() + WAIT;
            loop {
                let view = scout.view();
                if rule(&view) {
                    return view;
                }
                assert!(Instant::now() < deadline, "{view:?}");
                let _ = told.recv_timeout(Duration::from_millis(100));
            }
        };
        assert_eq!(scout.view().study, Study::Idle);
        let order = |at| SceneOrder {
            file: quadrants(),
            profile: None,
            at: seconds(at),
            follower: folder.clone(),
        };
        scout.look(Some(order(0.5)));
        assert!(matches!(scout.view().study, Study::Looking { .. }));
        let hint = Hint::point([0.3, 0.4]);
        scout.ask(hint);
        let view = until(&|view| view.under.is_some());
        assert_eq!(view.study, Study::Ready);
        let under = view.under.unwrap();
        assert_eq!(under.hint, hint);
        // Кто спросил об одной точке сам, слышит то же.
        let asked_once = |is_wanted: crate::looking::Watching<'_>| {
            things_at(&gpu(), &neural, &order(0.5), hint, is_wanted)
        };
        assert_eq!(asked_once(&|_| true).unwrap(), under);
        assert_eq!(asked_once(&|_| false), Err(EngineError::Cancelled));
        scout.look(Some(order(1.0)));
        assert_eq!(scout.view().under, None);
        until(&|view| view.study == Study::Ready);
        scout.look(Some(SceneOrder {
            file: "/нет/такого.mp4".into(),
            ..order(1.0)
        }));
        until(&|view| matches!(view.study, Study::Failed(_)));
        scout.look(None);
        until(&|view| view.study == Study::Idle);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
