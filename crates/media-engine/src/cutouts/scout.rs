//! Что лежит под мышью. Окно говорит, на какой кадр и куда смотрит человек, и никогда не ждёт.
//!
//! Кадр разглядывают один раз, а потом на каждый вопрос ответ приходит сразу. Мышь движется быстрее ответов,
//! поэтому очереди вопросов нет: важен только последний.
use crate::{
    error::{EngineError, Result},
    facets::Study,
    render::study::{StudyDirection, StudyFit, StudyReader},
    time::MediaTime,
};
use color::Profile;
use gpu::Gpu;
use neural::{
    Neural, NeuralError, Ticket, Urgency,
    follow::{Cutout, Hint, Reading, Silhouette, StudiedPicture},
};
use std::{
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Крупнее не нужно: сеть всё равно сжимает кадр в квадрат 1024 × 1024.
const FIT: StudyFit = StudyFit::Shortest(1024);
/// Как часто проверять, нужен ли ещё ответ, которого ждём.
const GLANCE: Duration = Duration::from_millis(30);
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
    pub reading: Reading,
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
        let outcome = order.as_ref().map(|order| self.studied(order));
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

    fn studied(&self, order: &SceneOrder) -> Result<StudiedPicture> {
        let (file, direction) = (order.file.clone(), StudyDirection::Later);
        let gpu = self.gpu.clone();
        let opened = StudyReader::open(gpu, file, order.profile, direction, order.at, FIT)?;
        let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
        let frame = reader.frame(order.at)?.ok_or(EngineError::NothingToTrack)?;
        // Декодер держит свои кадры в видеопамяти, а дальше он не нужен.
        drop(reader);
        let ticket = StudiedPicture::study(
            &self.gpu,
            &self.neural,
            order.follower.clone(),
            Urgency::Interactive,
            frame.picture,
        );
        self.awaited(&ticket, order)
    }

    fn answer(&self, order: &SceneOrder, hint: Hint) {
        let Some(picture) = &self.picture else {
            return;
        };
        let ticket = picture.ask(Urgency::Interactive, hint);
        let outcome = self.awaited(&ticket, order);
        let mut state = self.shared.lock();
        if !state.is_current(order) {
            return;
        }
        match outcome {
            Ok(cutouts) => {
                let (found, likely) = candidates(cutouts, hint);
                state.view.under = Some(Answer {
                    hint,
                    found,
                    likely,
                });
            }
            Err(error) => {
                eprintln!("Предмет под мышью не найден: {error}");
                state.view.study = Study::Failed(error);
            }
        }
    }

    /// Ждёт ответа сети, пока он нужен, и рассказывает, сколько готово.
    fn awaited<T>(&self, ticket: &Ticket<T>, order: &SceneOrder) -> Result<T> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(outcome) = ticket.wait(GLANCE) {
                return Ok(outcome?);
            }
            let mut state = self.shared.lock();
            if !state.is_current(order) {
                return Err(EngineError::Cancelled);
            }
            if Instant::now() > deadline {
                return Err(NeuralError::Stopped.into());
            }
            if let Study::Looking { share } = &mut state.view.study {
                *share = share.max(ticket.progress());
            }
            drop(state);
            (self.on_change)();
        }
    }
}

/// Разные предметы от маленького к большому и номер самого вероятного.
fn candidates(cutouts: Vec<Cutout>, hint: Hint) -> (Vec<Candidate>, usize) {
    // На ясный вопрос сеть отвечает первым ответом, и он важнее остальных.
    let clear = (!hint.is_vague())
        .then(|| cutouts.first().map(|cutout| cutout.reading))
        .flatten();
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
    let by_quality = known
        .iter()
        .rposition(|(_, quality, _)| *quality >= best - NEARLY_AS_GOOD);
    let by_hint = clear.and_then(|reading| known.iter().position(|it| it.2.reading == reading));
    let likely = by_hint.or(by_quality).unwrap_or(0);
    (known.into_iter().map(|it| it.2).collect(), likely)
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
    use neural::follow::{Clue, Side};

    const WAIT: Duration = Duration::from_secs(60);

    /// Круг радиуса `radius` клеток посреди квадрата.
    fn cutout(radius: f64, quality: f32, reading: u8) -> Cutout {
        const SIDE: u32 = 64;
        let numbers: Vec<f32> = (0..SIDE * SIDE / 16)
            .map(|word| {
                let bits = (0..16).map(|bit| {
                    let place = word * 16 + bit;
                    let (x, y) = (f64::from(place % SIDE), f64::from(place / SIDE));
                    u32::from((x - 32.0).hypot(y - 32.0) < radius) << bit
                });
                bits.sum::<u32>() as f32
            })
            .collect();
        Cutout {
            silhouette: Silhouette::read(SIDE, &numbers).unwrap(),
            quality,
            reading: Reading::from_number(reading).unwrap(),
        }
    }

    #[test]
    fn a_click_means_the_largest_thing_the_network_is_sure_of() {
        let point = Hint::point([0.5, 0.5]);
        let whole = cutout(20.0, 0.86, 1);
        let part = cutout(8.0, 0.92, 2);
        let haze = cutout(30.0, 0.4, 3);
        let answers = vec![whole.clone(), part.clone(), haze];
        let (found, likely) = candidates(answers, point);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].silhouette, part.silhouette);
        assert_eq!(found[likely].silhouette, whole.silhouette);
        // Почти одинаковые ответы — один предмет, пустой — ни одного.
        let answers = vec![whole, cutout(20.4, 0.8, 2), cutout(0.0, 0.99, 3)];
        assert_eq!(candidates(answers, point).0.len(), 1);
        assert_eq!(candidates(Vec::new(), point), (Vec::new(), 0));
        // На ясный вопрос отвечает первый ответ, даже если другой увереннее.
        let extra = Clue {
            at: [0.1, 0.1],
            side: Side::Extra,
        };
        let framed = Hint::new(Some([0.2, 0.2, 0.8, 0.8]), &[extra]).unwrap();
        let answers = vec![cutout(8.0, 0.5, 0), cutout(20.0, 0.9, 1)];
        let (found, likely) = candidates(answers, framed);
        assert_eq!(found[likely].reading.number(), 0);
    }

    /// Весь путь: файл → кадр → сеть → ответ, а новый кадр забывает прежний.
    #[test]
    fn a_frame_of_a_file_answers_about_any_hint() {
        let folder = std::env::temp_dir().join(format!("fasticut-scout-{}", std::process::id()));
        tiny_follow_model(&folder);
        let neural = Neural::start(gpu(), || {}).unwrap();
        let (tell, told) = std::sync::mpsc::channel();
        let scout = ObjectScout::start(gpu(), neural, move || {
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
        assert_eq!(view.under.unwrap().hint, hint);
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
