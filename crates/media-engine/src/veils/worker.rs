//! Накидки в своём потоке. Окно говорит, какие нужны, и никогда не ждёт.
use super::{
    CELLS,
    cover::cover,
    flat::{FlatView, Gains, SAMPLES},
    optics::{Filming, FrameEdges, filming},
    shelf::{Weaver, path_of, tidy},
};
use crate::{
    error::{EngineError, Result},
    render::study::{StudyDirection, StudyFit, StudyReader},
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
    let mut edges = Vec::with_capacity(veil.frames.len());
    let mut gains = Vec::with_capacity(veil.frames.len());
    let mut width = 1.0;
    for (number, frame) in veil.frames.iter().enumerate() {
        let share = number as f32 / veil.frames.len() as f32;
        if !watch(LEARNING + (1.0 - LEARNING) * share) {
            return Err(EngineError::Cancelled);
        }
        let Some(picture) = reader.frame(frame.from)? else {
            break;
        };
        width = f64::from(picture.picture.width());
        // Поверхность, которую не распрямить, не закрыта ничем, а свет на ней прежний.
        match view.look(&picture.picture, &frame.surface)? {
            Some(seen) => {
                weaver.add(frame.from, &cover(&seen.strangeness));
                edges.push(seen.edges);
                gains.push(seen.gains);
            }
            None => {
                weaver.add(frame.from, &[]);
                edges.push(FrameEdges::default());
                gains.push(vec![[1.0; 3]; CELLS * CELLS]);
            }
        }
    }
    let filming = filming(&edges, &shifts(&veil.frames, width));
    let softness = filming.softness.iter().map(|it| it / width).collect();
    let filming = Filming {
        softness,
        ..filming
    };
    weaver.write(&path, &filming, &without_blinks(&gains))
}

/// Свет, из которого убраны промахи одиночных кадров: у каждой клетки середина по трём соседним.
/// Настоящая перемена света длится дольше и остаётся как была.
fn without_blinks(gains: &[Gains]) -> Vec<Gains> {
    let last = gains.len().saturating_sub(1);
    let calm = |place: usize, cell: usize, channel: usize| {
        let near = [place.saturating_sub(1), place, (place + 1).min(last)];
        let [a, b, c] = near.map(|place| gains[place][cell][channel]);
        a.min(b).max(a.max(b).min(c))
    };
    (0..gains.len())
        .map(|place| {
            let cells = 0..gains[place].len();
            cells
                .map(|cell| [0, 1, 2].map(|channel| calm(place, cell, channel)))
                .collect()
        })
        .collect()
}

/// На сколько пикселей поверхность сдвигается за каждый кадр. `width` — ширина картинки.
fn shifts(frames: &[VeilFrame], width: f64) -> Vec<[f64; 2]> {
    let middle = |frame: &VeilFrame| {
        let corners = frame.surface.0;
        [0, 1].map(|axis| corners.iter().map(|it| it[axis]).sum::<f64>() / 4.0 * width)
    };
    let last = frames.len().saturating_sub(1);
    (0..frames.len())
        .map(|place| {
            // Выдержка стоит посередине между соседними кадрами.
            let (before, after) = (place.saturating_sub(1), (place + 1).min(last));
            let (from, to) = (middle(&frames[before]), middle(&frames[after]));
            let steps = (after - before).max(1) as f64;
            [0, 1].map(|axis| (to[axis] - from[axis]) / steps)
        })
        .collect()
}

fn open(gpu: &Gpu, veil: &Veil) -> Result<StudyReader> {
    let first = veil.frames.first().ok_or(EngineError::NothingToTrack)?;
    let opened = StudyReader::open(
        gpu.clone(),
        veil.source.clone(),
        veil.profile,
        StudyDirection::Later,
        first.from,
        StudyFit::Longest(LONGEST_SIDE),
    )?;
    opened.ok_or(EngineError::NothingToTrack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_wrong_frame_does_not_blink_but_a_lamp_does() {
        // Третий кадр ошибся, а с шестого лампа погасла.
        let lit = [1.0, 1.0, 1.6, 1.0, 1.0, 0.4, 0.4, 0.4];
        let gains: Vec<Gains> = lit.iter().map(|it| vec![[*it; 3]; 2]).collect();
        let calm = without_blinks(&gains);
        let calm: Vec<f32> = calm.iter().map(|it| it[1][2]).collect();
        assert_eq!(calm, [1.0, 1.0, 1.0, 1.0, 1.0, 0.4, 0.4, 0.4]);
    }
}
