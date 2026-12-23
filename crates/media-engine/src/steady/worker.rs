//! Стабилизация в своём потоке. Окно говорит, что нужно, и никогда не ждёт.
use super::{
    Filmed, Steadied, SteadyNeed,
    path::{SteadyWish, solve},
    record::{Record, path_of},
    watch::Watcher,
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyReader},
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
    done: Vec<(Filmed, SteadyWish, Outcome)>,
    current: Option<(Filmed, f32)>,
    /// Растёт с каждым готовым ответом.
    edition: u64,
    is_closed: bool,
}

impl State {
    fn outcome(&self, need: &SteadyNeed) -> Option<&Outcome> {
        let mut done = self.done.iter();
        done.find(|(filmed, wish, _)| *filmed == need.filmed && *wish == need.wish)
            .map(|(_, _, outcome)| outcome)
    }

    /// Прежний ответ для того же материала: он стоит на экране, пока ползунок досчитывается.
    fn earlier(&self, need: &SteadyNeed) -> Option<Arc<Steadied>> {
        let done = self.done.iter().rev();
        let same = done.filter(|(filmed, _, _)| *filmed == need.filmed);
        same.filter_map(|(_, _, outcome)| outcome.clone().ok())
            .next()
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
            state
                .done
                .retain(|(filmed, _, _)| needs.iter().any(|need| need.filmed == *filmed));
            state.needs = needs;
            self.shared.changed.notify_all();
        }
    }

    /// `None`: клип о стабилизации не просил.
    pub fn progress(&self, clip: u64) -> Option<SteadyProgress> {
        let state = self.shared.lock();
        let need = state.needs.iter().find(|need| need.clip == clip)?;
        Some(match state.outcome(need) {
            Some(Ok(steadied)) => SteadyProgress::Ready(steadied.clone()),
            Some(Err(error)) => SteadyProgress::Failed(error.clone()),
            None => {
                let current = state.current.as_ref();
                let current = current.filter(|(filmed, _)| *filmed == need.filmed);
                SteadyProgress::Working(current.map_or(0.0, |(_, share)| *share))
            }
        })
    }

    /// Что показывать у клипов сейчас: готовый ответ или прежний, пока новый считается.
    pub fn shown(&self) -> Vec<(u64, Arc<Steadied>)> {
        let state = self.shared.lock();
        let needs = state.needs.iter();
        needs
            .filter_map(|need| {
                let shown = match state.outcome(need) {
                    Some(outcome) => outcome.clone().ok(),
                    None => state.earlier(need),
                };
                Some((need.clip, shown?))
            })
            .collect()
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
            state.current = Some((need.filmed.clone(), 0.0));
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
        state.current = Some((need.filmed.clone(), share));
        // Ползунок могли сдвинуть, но замер от него не зависит: бросать его незачем.
        !state.is_closed && state.needs.iter().any(|it| it.filmed == need.filmed)
    };
    let outcome = records.steady(need, &mut watch);
    let mut state = shared.lock();
    state.current = None;
    if matches!(outcome, Err(EngineError::Cancelled)) {
        return;
    }
    if let Err(error) = &outcome {
        eprintln!(
            "Тряска в {} не убрана: {error}",
            need.filmed.source.display()
        );
    }
    // Прежние ответы для этого материала больше не нужны, если их никто не ждёт.
    let needs = std::mem::take(&mut state.needs);
    state.done.retain(|(filmed, wish, _)| {
        *filmed != need.filmed
            || needs
                .iter()
                .any(|it| it.filmed == *filmed && it.wish == *wish)
    });
    state.needs = needs;
    state.done.push((need.filmed.clone(), need.wish, outcome));
    state.edition += 1;
}

/// Считает всё, чего не хватает, и только потом возвращается: так готовят экспорт. Клип, с которым
/// не вышло, экспорт не останавливает: в окне он выглядит так же.
pub fn steady_now(
    gpu: &Gpu,
    shelf: &SteadyShelf,
    needs: &[SteadyNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<(u64, Arc<Steadied>)>> {
    let mut records = Records::new(gpu.clone(), shelf.clone());
    let count = needs.len() as f32;
    let mut ready = Vec::with_capacity(needs.len());
    for (done, need) in needs.iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        match records.steady(need, &mut watch) {
            Ok(steadied) => ready.push((need.clip, steadied)),
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(error) => eprintln!(
                "Тряска в {} не убрана: {error}",
                need.filmed.source.display()
            ),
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
        let record = self.record(&need.filmed, watch)?;
        let steadied = solve(&record.poses, record.aspect, &need.wish);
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
        let record = match Record::read(&path) {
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
