//! Накидки в своём потоке. Окно говорит, какие нужны, и никогда не ждёт.
use super::{
    cover::cover,
    flat::{FlatView, SAMPLES},
    shelf::{Weaver, path_of, tidy},
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyReader},
    timeline::{Veil, VeilFrame, VeilNeed},
};
use gpu::Gpu;
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// Крупнее кадр не нужен: распрямлённый вид всё равно меньше.
const LONGEST_SIDE: u32 = 1920;
/// Меньше кадров о чистой поверхности ничего не говорят.
const LEAST_FRAMES: usize = 5;
/// Поверхность, которая отличается сама от себя сильнее, меняется: на ней что-то показывают.
const LIVELY: f32 = 0.06;

/// Как идёт работа над накидкой клипа.
#[derive(Clone, Debug, PartialEq)]
pub enum VeilProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(EngineError),
}

#[derive(Default)]
struct State {
    needs: Vec<VeilNeed>,
    /// Чем кончилось. Помним, пока накидка нужна.
    done: Vec<(Arc<Veil>, Result<()>)>,
    current: Option<(Arc<Veil>, f32)>,
    is_closed: bool,
}

impl State {
    fn outcome(&self, veil: &Arc<Veil>) -> Option<&Result<()>> {
        let mut done = self.done.iter();
        done.find(|(known, _)| is_same(known, veil))
            .map(|(_, outcome)| outcome)
    }

    fn is_wanted(&self, veil: &Arc<Veil>) -> bool {
        !self.is_closed && self.needs.iter().any(|need| is_same(&need.veil, veil))
    }
}

/// Сравнение кадров дорогое, а чаще всего это одна и та же накидка.
fn is_same(a: &Arc<Veil>, b: &Arc<Veil>) -> bool {
    Arc::ptr_eq(a, b) || a == b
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

pub struct VeilMaker {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl VeilMaker {
    /// `shelf_limit` — сколько байт на диске могут занимать накидки. `on_change` зовётся с потока
    /// работника, когда готова ещё одна или что-то не вышло.
    pub fn start(
        gpu: Gpu,
        shelf_limit: u64,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("veil-maker".into())
            .spawn(move || {
                while let Some(veil) = wait_for_work(&known) {
                    fulfil(&known, &gpu, &veil, shelf_limit);
                    on_change();
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Говорит, что нужно теперь. Прежние просьбы забываются, лишняя работа бросается.
    pub fn want(&self, needs: Vec<VeilNeed>) {
        let mut state = self.shared.lock();
        if state.needs != needs {
            state
                .done
                .retain(|(known, _)| needs.iter().any(|need| is_same(&need.veil, known)));
            state.needs = needs;
            self.shared.changed.notify_all();
        }
    }

    /// `None`: клип о накидке не просил.
    pub fn progress(&self, clip: u64) -> Option<VeilProgress> {
        let state = self.shared.lock();
        let need = state.needs.iter().find(|need| need.clip == clip)?;
        Some(match state.outcome(&need.veil) {
            Some(Ok(())) => VeilProgress::Ready,
            Some(Err(error)) => VeilProgress::Failed(error.clone()),
            None => {
                let current = state.current.as_ref();
                let current = current.filter(|(veil, _)| is_same(veil, &need.veil));
                VeilProgress::Working(current.map_or(0.0, |(_, share)| *share))
            }
        })
    }

    /// Сколько накидок уже готово: по этому числу видно, что картинку пора обновить.
    pub fn ready_count(&self) -> usize {
        let state = self.shared.lock();
        state.done.iter().filter(|(_, it)| it.is_ok()).count()
    }
}

impl Drop for VeilMaker {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток накидок закончился паникой");
        }
    }
}

/// Ждёт следующую накидку. `None` — пора закрываться.
fn wait_for_work(shared: &Shared) -> Option<Arc<Veil>> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        let mut waiting = state.needs.iter().map(|need| &need.veil);
        if let Some(veil) = waiting.find(|veil| state.outcome(veil).is_none()) {
            let veil = veil.clone();
            state.current = Some((veil.clone(), 0.0));
            return Some(veil);
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn fulfil(shared: &Shared, gpu: &Gpu, veil: &Arc<Veil>, shelf_limit: u64) {
    let mut watch = |share: f32| {
        let mut state = shared.lock();
        state.current = Some((veil.clone(), share));
        state.is_wanted(veil)
    };
    let outcome = make(gpu, veil, &mut watch);
    if outcome.is_ok()
        && let Err(error) = tidy(veil.shelf.folder(), shelf_limit)
    {
        // Работе это не мешает: место освободится в следующий раз.
        eprintln!("Старые накидки не удалены: {error}");
    }
    let mut state = shared.lock();
    state.current = None;
    if outcome == Err(EngineError::Cancelled) {
        return;
    }
    if let Err(error) = &outcome {
        eprintln!("Накидка для {} не вышла: {error}", veil.source.display());
    }
    state.done.push((veil.clone(), outcome));
}

/// Готовит всё, чего не хватает, и только потом возвращается: в готовом файле рука должна пройти
/// перед наклейкой. Накидка, которая не вышла, экспорт не останавливает: в окне клип выглядит так
/// же.
pub fn make_now(
    gpu: &Gpu,
    needs: &[VeilNeed],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let count = needs.len() as f32;
    for (done, need) in needs.iter().enumerate() {
        let mut watch = |share: f32| {
            progress((done as f32 + share) / count);
            !cancel.load(Ordering::Relaxed)
        };
        match make(gpu, &need.veil, &mut watch) {
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(error) => eprintln!(
                "Накидка для {} не вышла: {error}",
                need.veil.source.display()
            ),
            Ok(()) => {}
        }
    }
    Ok(())
}

/// Считает одну накидку, если её ещё нет. `watch` получает готовую долю и отвечает, продолжать ли.
fn make(gpu: &Gpu, veil: &Veil, watch: &mut dyn FnMut(f32) -> bool) -> Result<()> {
    let path: PathBuf = path_of(veil)?;
    if path.is_file() {
        return Ok(());
    }
    let sure: Vec<VeilFrame> = veil
        .frames
        .iter()
        .filter(|it| it.is_sure)
        .copied()
        .collect();
    if sure.len() < LEAST_FRAMES {
        return Err(EngineError::NothingToTrack);
    }
    /// Первый проход — только редкие кадры, второй — все: доли работы примерно такие.
    const LEARNING: f32 = 0.25;
    let view = FlatView::new(gpu.clone())?;
    let samples = sure.len().min(SAMPLES);
    let mut reader = open(gpu, veil)?;
    let mut learned = 0;
    for number in 0..samples {
        // Кадры разбросаны по всей длине, но краёв не касаются.
        let frame = &sure[(2 * number + 1) * sure.len() / (2 * samples)];
        if !watch(LEARNING * number as f32 / samples as f32) {
            return Err(EngineError::Cancelled);
        }
        if let Some(picture) = reader.frame(frame.from)?
            && view.sample(learned, &picture.picture, &frame.surface)?
        {
            learned += 1;
        }
    }
    if learned < LEAST_FRAMES {
        return Err(EngineError::NothingToTrack);
    }
    if view.learn(learned)? > LIVELY {
        return Err(EngineError::SurfaceChanges);
    }
    // Читатель идёт только вперёд: для второго прохода файл открывается заново.
    drop(reader);
    let mut reader = open(gpu, veil)?;
    let mut weaver = Weaver::default();
    for (number, frame) in veil.frames.iter().enumerate() {
        let share = number as f32 / veil.frames.len() as f32;
        if !watch(LEARNING + (1.0 - LEARNING) * share) {
            return Err(EngineError::Cancelled);
        }
        let Some(picture) = reader.frame(frame.from)? else {
            break;
        };
        let strangeness = view.strangeness(&picture.picture, &frame.surface)?;
        let cover = strangeness.map_or_else(Vec::new, |map| cover(&map));
        weaver.add(frame.from, &cover);
    }
    weaver.write(&path)
}

fn open(gpu: &Gpu, veil: &Veil) -> Result<StudyReader> {
    let first = veil.frames.first().ok_or(EngineError::NothingToTrack)?;
    let opened = StudyReader::open(
        gpu.clone(),
        veil.source.clone(),
        veil.profile,
        StudyDirection::Later,
        first.from,
        LONGEST_SIDE,
    )?;
    opened.ok_or(EngineError::NothingToTrack)
}
