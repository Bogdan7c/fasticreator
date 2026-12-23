//! Стабилизация в своём потоке. Окно говорит, что нужно, и никогда не ждёт.
use super::{
    Filmed, HeldFrame, Steadied, SteadyBy, SteadyNeed,
    grid::{COLUMNS, ROWS},
    path::solve,
    record::{Record, path_of},
    watch::{Pose, Watcher},
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyReader},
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

/// Готовый путь или причина, почему его нет.
type Outcome = Result<Arc<Steadied>>;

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
    fn outcome(&self, need: &SteadyNeed) -> Option<&Outcome> {
        let mut done = self.done.iter();
        done.find(|(known, _)| known == need)
            .map(|(_, outcome)| outcome)
    }

    /// Прежний ответ о том же материале: он стоит на экране, пока считается новый.
    fn earlier(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
        let mut same = self.done.iter().rev().filter_map(|(known, outcome)| {
            let is_same = known.by.is_about_same(&need.by);
            outcome.as_ref().ok().filter(|_| is_same)
        });
        same.next().cloned()
    }

    /// Забывает ответы, которые больше не нужны ни сами, ни на время счёта.
    fn tidy(&mut self) {
        let Self { needs, done, .. } = self;
        let is_ready = |need: &SteadyNeed| done.iter().any(|(known, _)| known == need);
        let waiting: Vec<_> = needs
            .iter()
            .filter(|need| !is_ready(need))
            .cloned()
            .collect();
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
                Some(Ok(steadied)) => SteadyProgress::Ready(steadied.clone()),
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
            Some(outcome) => outcome.as_ref().ok().cloned(),
            None => state.earlier(need),
        }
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
    if matches!(outcome, Err(EngineError::Cancelled)) {
        return;
    }
    if let Err(error) = &outcome {
        eprintln!("Тряска не убрана: {error}");
    }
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
            Ok(steadied) => ready.push(Some(steadied)),
            Err(error) => {
                eprintln!("Тряска не убрана: {error}");
                ready.push(None);
            }
        }
    }
    Ok(ready)
}

/// Замеры, которые уже есть в памяти и на диске.
struct Records {
    gpu: Gpu,
    shelf: SteadyShelf,
    /// Недавние стоят в конце.
    known: Vec<(Filmed, Arc<Record>)>,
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
        let steadied = match &need.by {
            SteadyBy::Camera(filmed) => {
                let record = self.record(filmed, watch)?;
                solve(&record.poses, record.aspect, &need.wish)
            }
            SteadyBy::Object { aspect, frames } => solve(&poses_of(frames), *aspect, &need.wish),
        };
        if steadied.is_empty() {
            return Err(EngineError::NothingToTrack);
        }
        Ok(Arc::new(steadied))
    }

    fn record(
        &mut self,
        filmed: &Filmed,
        watch: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Arc<Record>> {
        let known = self.known.iter().position(|(known, _)| known == filmed);
        if let Some(place) = known {
            let known = self.known.remove(place);
            let record = known.1.clone();
            self.known.push(known);
            return Ok(record);
        }
        let path = path_of(&self.shelf.folder, filmed)?;
        // Клип укоротили: замер длинного отрезка уже знает о нём всё, смотреть файл снова незачем.
        let part = || {
            self.known
                .iter()
                .rev()
                .find_map(|known| part_of(known, filmed))
        };
        let record = match Record::read(&path).or_else(part) {
            Some(record) => record,
            None => self.measure(filmed, &path, watch)?,
        };
        let record = Arc::new(record);
        if self.known.len() >= REMEMBERED {
            self.known.remove(0);
        }
        self.known.push((filmed.clone(), record.clone()));
        Ok(record)
    }

    fn measure(
        &self,
        filmed: &Filmed,
        path: &Path,
        watch: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Record> {
        let record = measure(&self.gpu, filmed, watch)?;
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
fn part_of((known, record): &(Filmed, Arc<Record>), wanted: &Filmed) -> Option<Record> {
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
        LONGEST_SIDE,
    )?;
    let mut reader = opened.ok_or(EngineError::NothingToTrack)?;
    let size = reader.size();
    let mut watcher = Watcher::new(gpu.clone(), size)?;
    let whole = filmed.span.duration().as_secs_f64().max(f64::EPSILON);
    let mut next = Some(filmed.span.start);
    let mut seen = None;
    while let Some(at) = next.filter(|at| seen.is_none() || *at < filmed.span.end) {
        let passed = at.saturating_sub(filmed.span.start).as_secs_f64();
        if !watch((passed / whole).clamp(0.0, 1.0) as f32) {
            return Err(EngineError::Cancelled);
        }
        let Some(frame) = reader.frame(at)? else {
            break;
        };
        // Файл кончился: читатель удерживает последний кадр.
        if seen == Some(frame.from) {
            break;
        }
        watcher.see(frame.from, &frame.picture)?;
        seen = Some(frame.from);
        next = frame.until;
    }
    let poses = watcher.finish()?;
    if poses.is_empty() {
        return Err(EngineError::NothingToTrack);
    }
    Ok(Record {
        aspect: f64::from(size.height) / f64::from(size.width),
        poses,
    })
}
