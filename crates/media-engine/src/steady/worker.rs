//! Стабилизация в своём потоке. Окно говорит, что нужно, и никогда не ждёт.
use super::{
    Filmed, HeldFrame, Steadied, SteadyBy, SteadyNeed,
    edges::{EdgePart, edges_of},
    grid::{COLUMNS, ROWS},
    path::{solve, solve_with_edges},
    record::{Record, path_by, path_of},
    watch::{Pose, Watcher},
};
use crate::{
    error::{EngineError, Result},
    fingerprint::SeenFile,
    render::study::{StudyDirection, StudyFit, StudyReader},
    tracking::motion::Motion,
    veils::tidy,
};
use gpu::Gpu;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// Точнее искать незачем: точки находятся до сотых долей пикселя.
const LONGEST_SIDE: u32 = 1280;
/// Сколько замеров держать в памяти: ползунок двигают много раз подряд.
const REMEMBERED: usize = 8;

/// Где лежат замеры и сколько места им можно занять.
#[derive(Clone, Debug)]
pub struct SteadyShelf {
    pub folder: PathBuf,
    /// Где лежат края кадров. Их пишет [`super::make_edges`].
    pub edges: PathBuf,
    pub limit: u64,
}

/// Как идёт работа над клипом.
#[derive(Clone, Debug, PartialEq)]
pub enum SteadyProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready(Arc<Steadied>),
    Failed(EngineError),
}

/// Готовый путь.
#[derive(Clone, Debug)]
struct Answer {
    steadied: Arc<Steadied>,
    /// Каких кусков краёв ещё нет: с ними картинку пришлось бы приближать меньше.
    lacks: Vec<EdgePart>,
    /// Последний недостающий кусок появился: ответ пора посчитать заново.
    is_outdated: bool,
}

impl Answer {
    fn receive(&mut self, part: &EdgePart) {
        let before = self.lacks.len();
        self.lacks.retain(|lack| lack != part);
        self.is_outdated |= before > 0 && self.lacks.is_empty();
    }
}

/// Готовый путь или причина, почему его нет.
type Outcome = Result<Answer>;

#[derive(Default)]
struct State {
    needs: Vec<SteadyNeed>,
    done: Vec<(SteadyNeed, Outcome)>,
    current: Option<(SteadyBy, f32)>,
    /// Растёт с каждым готовым ответом.
    edition: u64,
    is_closed: bool,
}

impl State {
    /// Ответ на нынешний вопрос. Тот, что ждёт пересчёта, сюда не попадает.
    fn outcome(&self, need: &SteadyNeed) -> Option<&Outcome> {
        let mut done = self.done.iter();
        let (_, outcome) = done.find(|(known, _)| known == need)?;
        let is_outdated = outcome.as_ref().is_ok_and(|answer| answer.is_outdated);
        (!is_outdated).then_some(outcome)
    }

    /// Прежний ответ о том же материале: он стоит на экране, пока считается новый.
    fn earlier(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
        let mut same = self.done.iter().rev().filter_map(|(known, outcome)| {
            let is_same = known.by.is_about_same(&need.by);
            outcome.as_ref().ok().filter(|_| is_same)
        });
        same.next().map(|answer| answer.steadied.clone())
    }

    /// Забывает ответы, которые больше не нужны ни сами, ни на время счёта.
    fn tidy(&mut self) {
        let waiting: Vec<_> = self
            .needs
            .iter()
            .filter(|need| self.outcome(need).is_none())
            .cloned()
            .collect();
        let Self { needs, done, .. } = self;
        done.retain(|(known, _)| {
            needs.contains(known) || waiting.iter().any(|need| need.by.is_about_same(&known.by))
        });
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Под замком только списки: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct SteadyMaker {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl SteadyMaker {
    /// `on_change` зовётся с потока работника, когда готов ещё один ответ.
    pub fn start(
        gpu: Gpu,
        shelf: SteadyShelf,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("steady-maker".into())
            .spawn(move || {
                let mut records = Records::new(gpu, shelf);
                while let Some(need) = wait_for_work(&known) {
                    fulfil(&known, &mut records, &need);
                    on_change();
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Говорит, что нужно теперь. Прежние просьбы забываются, лишняя работа бросается.
    pub fn want(&self, needs: Vec<SteadyNeed>) {
        let mut state = self.shared.lock();
        if state.needs != needs {
            state.needs = needs;
            state.tidy();
            self.shared.changed.notify_all();
        }
    }

    /// `None`: об этом не просили.
    pub fn progress(&self, need: &SteadyNeed) -> Option<SteadyProgress> {
        let state = self.shared.lock();
        state
            .needs
            .contains(need)
            .then(|| match state.outcome(need) {
                Some(Ok(answer)) => SteadyProgress::Ready(answer.steadied.clone()),
                Some(Err(error)) => SteadyProgress::Failed(error.clone()),
                None => {
                    let current = state.current.as_ref();
                    let current = current.filter(|(by, _)| *by == need.by);
                    SteadyProgress::Working(current.map_or(0.0, |(_, share)| *share))
                }
            })
    }

    /// Что показывать сейчас: готовый ответ или прежний, пока считается новый.
    pub fn shown(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
        let state = self.shared.lock();
        match state.outcome(need) {
            Some(outcome) => outcome.as_ref().ok().map(|answer| answer.steadied.clone()),
            None => state.earlier(need),
        }
    }

    /// Куски краёв, без которых готовые ответы приближают картинку сильнее, чем нужно. Первыми стоят
    /// те, о ком попросили раньше.
    pub fn lacking_edges(&self) -> Vec<EdgePart> {
        let state = self.shared.lock();
        let answers = state.needs.iter().filter_map(|need| state.outcome(need));
        let mut lacking = Vec::new();
        for part in answers.flatten().flat_map(|answer| &answer.lacks) {
            if !lacking.contains(part) {
                lacking.push(part.clone());
            }
        }
        lacking
    }

    /// На диске появился кусок краёв `part`: ответы, которым он был нужен, посчитаются заново, а до
    /// тех пор на экране стоят прежние.
    pub fn edges_arrived(&self, part: &EdgePart) {
        let mut state = self.shared.lock();
        for (_, outcome) in &mut state.done {
            if let Ok(answer) = outcome {
                answer.receive(part);
            }
        }
        self.shared.changed.notify_all();
    }

    /// Меняется с каждым готовым ответом: по этому числу видно, что картинку пора обновить.
    pub fn edition(&self) -> u64 {
        self.shared.lock().edition
    }
}

impl Drop for SteadyMaker {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток стабилизации закончился паникой");
        }
    }
}

/// Ждёт следующую просьбу. `None` — пора закрываться.
fn wait_for_work(shared: &Shared) -> Option<SteadyNeed> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        let mut waiting = state.needs.iter();
        if let Some(need) = waiting.find(|need| state.outcome(need).is_none()) {
            let need = need.clone();
            state.current = Some((need.by.clone(), 0.0));
            return Some(need);
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn fulfil(shared: &Shared, records: &mut Records, need: &SteadyNeed) {
    let mut watch = |share: f32| {
        let mut state = shared.lock();
        state.current = Some((need.by.clone(), share));
        // Ползунок могли сдвинуть, но замер от него не зависит: бросать его незачем.
        !state.is_closed && state.needs.iter().any(|known| known.by == need.by)
    };
    let outcome = records.steady(need, &mut watch);
    let mut state = shared.lock();
    state.current = None;
    // Файл заменили посреди замера: ответа о нём ещё нет, и за дело возьмутся снова.
    let has_no_answer = matches!(
        outcome,
        Err(EngineError::Cancelled | EngineError::SourceChanged(_))
    );
    if has_no_answer {
        return;
    }
    if let Err(error) = &outcome {
        eprintln!("Тряска не убрана: {error}");
    }
    state.done.retain(|(known, _)| known != need);
    state.done.push((need.clone(), outcome));
    state.tidy();
    state.edition += 1;
}

/// Считает всё, чего не хватает, и только потом возвращается: так готовят экспорт. Ответы стоят в
/// порядке просьб; `None` — не вышло, и клип показывают как снят, так же как в окне.
pub fn steady_now(
    gpu: &Gpu,
    shelf: &SteadyShelf,
    needs: &[SteadyNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<Option<Arc<Steadied>>>> {
    let mut records = Records::new(gpu.clone(), shelf.clone());
    let count = needs.len() as f32;
    let mut ready = Vec::with_capacity(needs.len());
    for (done, need) in needs.iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        match records.steady(need, &mut watch) {
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Ok(answer) => ready.push(Some(answer.steadied)),
            Err(error) => {
                eprintln!("Тряска не убрана: {error}");
                ready.push(None);
            }
        }
    }
    Ok(ready)
}

/// Пути, для которых всё уже лежит на диске, и куски краёв, без которых они приближают картинку
/// сильнее. Ни одного файла с видео здесь не открывается: после этого в том же процессе можно
/// кодировать. `None` — замера нет.
pub fn steady_known(
    shelf: &SteadyShelf,
    needs: &[SteadyNeed],
) -> (Vec<Option<Arc<Steadied>>>, Vec<EdgePart>) {
    let mut lacking: Vec<EdgePart> = Vec::new();
    let known = needs.iter().map(|need| {
        let (poses, aspect) = match &need.by {
            SteadyBy::Camera(filmed) => {
                let path = path_of(&shelf.folder, filmed).ok()?;
                let record = Record::read(&path)?;
                (record.poses, record.aspect)
            }
            SteadyBy::Object { aspect, frames } => (poses_of(frames), *aspect),
        };
        let answer = answer(shelf, need, &poses, aspect).ok()?;
        for part in answer.lacks {
            if !lacking.contains(&part) {
                lacking.push(part);
            }
        }
        Some(answer.steadied)
    });
    let known = known.collect();
    (known, lacking)
}

/// Придумывает путь по известному движению камеры.
fn answer(shelf: &SteadyShelf, need: &SteadyNeed, poses: &[Pose], aspect: f64) -> Outcome {
    let edges = match &need.fill {
        Some(filmed) => edges_of(&shelf.edges, filmed, poses),
        None => Err(Vec::new()),
    };
    let (steadied, lacks) = match edges {
        Ok(edges) => (
            solve_with_edges(poses, &edges, aspect, &need.wish),
            Vec::new(),
        ),
        Err(lacks) => (solve(poses, aspect, &need.wish), lacks),
    };
    if steadied.is_empty() {
        return Err(EngineError::NothingToTrack);
    }
    Ok(Answer {
        steadied: Arc::new(steadied),
        lacks,
        is_outdated: false,
    })
}

/// Замеры, которые уже есть в памяти и на диске.
struct Records {
    gpu: Gpu,
    shelf: SteadyShelf,
    /// Недавние стоят в конце. Файл здесь — каким его мерили.
    known: Vec<(SeenFile, Filmed, Arc<Record>)>,
}

impl Records {
    const fn new(gpu: Gpu, shelf: SteadyShelf) -> Self {
        Self {
            gpu,
            shelf,
            known: Vec::new(),
        }
    }

    fn steady(&mut self, need: &SteadyNeed, watch: &mut dyn FnMut(f32) -> bool) -> Outcome {
        let (poses, aspect) = match &need.by {
            SteadyBy::Camera(filmed) => {
                let record = self.record(filmed, watch)?;
                (record.poses.clone(), record.aspect)
            }
            SteadyBy::Object { aspect, frames } => (poses_of(frames), *aspect),
        };
        answer(&self.shelf, need, &poses, aspect)
    }

    fn record(
        &mut self,
        filmed: &Filmed,
        watch: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Arc<Record>> {
        let file = SeenFile::of(&filmed.source)?;
        // Файл под прежним именем заменили: всё, что о нём помнили, — не о нём.
        self.known
            .retain(|(known, ..)| known.path() != file.path() || *known == file);
        let known = self.known.iter().position(|(_, known, _)| known == filmed);
        if let Some(place) = known {
            let known = self.known.remove(place);
            let record = known.2.clone();
            self.known.push(known);
            return Ok(record);
        }
        let path = path_by(&file, &self.shelf.folder, filmed);
        // Клип укоротили: замер длинного отрезка уже знает о нём всё, смотреть файл снова незачем.
        let part = || {
            self.known
                .iter()
                .rev()
                .find_map(|known| part_of(known, filmed))
        };
        let record = match Record::read(&path).or_else(part) {
            Some(record) => record,
            None => self.measure(filmed, (&file, &path), watch)?,
        };
        let record = Arc::new(record);
        if self.known.len() >= REMEMBERED {
            self.known.remove(0);
        }
        self.known.push((file, filmed.clone(), record.clone()));
        Ok(record)
    }

    fn measure(
        &self,
        filmed: &Filmed,
        (file, path): (&SeenFile, &Path),
        watch: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Record> {
        let record = measure(&self.gpu, filmed, watch)?;
        file.check()?;
        // Замер, который не лёг на диск, всё равно годится: его повторят в следующий раз.
        let kept = record.write(path).and_then(|()| {
            tidy(&self.shelf.folder, self.shelf.limit).map_err(|error| EngineError::Output {
                path: self.shelf.folder.clone(),
                reason: error.to_string(),
            })
        });
        if let Err(error) = kept {
            eprintln!("Замер тряски не сохранён: {error}");
        }
        Ok(record)
    }
}

/// Замер отрезка `wanted`, если он лежит внутри известного.
fn part_of(
    (_, known, record): &(SeenFile, Filmed, Arc<Record>),
    wanted: &Filmed,
) -> Option<Record> {
    let is_inside = known.source == wanted.source
        && known.profile == wanted.profile
        && known.span.start <= wanted.span.start
        && wanted.span.end <= known.span.end;
    is_inside.then(|| record.within(wanted.span))?
}

/// Путь предмета как путь камеры: если вернуть его на место, предмет встанет.
fn poses_of(frames: &[HeldFrame]) -> Vec<Pose> {
    let home = frames.first().map_or([0.0; 2], |frame| frame.place);
    let poses = frames.iter().map(|frame| Pose {
        from: frame.from,
        scene: 1,
        motion: Motion::shift([0, 1].map(|axis| frame.place[axis] - home[axis])),
        bends: [[0.0; 2]; COLUMNS * ROWS],
        is_sure: true,
    });
    poses.collect()
}

/// Смотрит отрезок кадр за кадром. `watch` получает готовую долю и отвечает, продолжать ли.
pub(super) fn measure(
    gpu: &Gpu,
    filmed: &Filmed,
    watch: &mut dyn FnMut(f32) -> bool,
) -> Result<Record> {
    let opened = StudyReader::open(
        gpu.clone(),
        filmed.source.clone(),
        filmed.profile,
        StudyDirection::Later,
        filmed.span.start,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
    let size = reader.size();
    let mut watcher = Watcher::new(gpu.clone(), size)?;
    let whole = filmed.span.duration().as_secs_f64().max(f64::EPSILON);
    reader.walk(filmed.span, |frame| {
        let passed = frame.from.saturating_sub(filmed.span.start).as_secs_f64();
        if !watch((passed / whole).clamp(0.0, 1.0) as f32) {
            return Err(EngineError::Cancelled);
        }
        watcher.see(frame.from, &frame.picture)
    })?;
    let poses = watcher.finish()?;
    // Ни одного кадра, на котором было бы за что зацепиться.
    if !poses.iter().any(|pose| pose.is_sure) {
        return Err(EngineError::NothingToTrack);
    }
    Ok(Record {
        aspect: f64::from(size.height) / f64::from(size.width),
        poses,
    })
}
