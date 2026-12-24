//! Маски в своём потоке. Окно говорит, какие нужны, и никогда не ждёт.
use super::{
    Films, MakingOrder, OpenFilm,
    making::{Watch, make},
    scouts::Networks,
};
use crate::{
    error::{EngineError, Result},
    timeline::{Cutout, CutoutNeed},
};
use gpu::Gpu;
use neural::{Neural, Urgency};
use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Чаще обновлять картинку незачем: глаз и так видит, что маска растёт, а каждое обновление стоит окну работы.
const NEWS_EVERY: Duration = Duration::from_millis(400);

/// Как идёт работа над маской.
#[derive(Clone, Debug, PartialEq)]
pub enum CutoutProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(EngineError),
}

#[derive(Default)]
struct State {
    needs: Vec<CutoutNeed>,
    order: MakingOrder,
    /// Чем кончилось. Помним, пока маска нужна.
    done: Vec<(CutoutNeed, Result<()>)>,
    current: Option<(CutoutNeed, f32)>,
    /// Сколько раз готовых кадров прибавилось.
    edition: u64,
    /// Когда об этом сказали в последний раз.
    told: Option<Instant>,
    /// Работа отложена: видеокарта нужна для более важного.
    is_held: bool,
    is_closed: bool,
}

impl State {
    fn outcome(&self, need: &CutoutNeed) -> Option<&Result<()>> {
        let mut done = self.done.iter();
        done.find(|(known, _)| known == need)
            .map(|(_, outcome)| outcome)
    }

    /// Самая нужная из масок, которые ещё не готовы.
    fn first(&self) -> Option<&CutoutNeed> {
        let mut waiting = self.needs.iter();
        waiting.find(|need| self.outcome(need).is_none())
    }

    /// Работу, которую обогнала более нужная, тоже бросают: готовые кадры на диске, и вернуться к ней недорого.
    fn is_wanted(&self, need: &CutoutNeed) -> bool {
        !self.is_closed && self.first() == Some(need)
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

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Нужна ли ещё работа. Отложенная ждёт здесь.
    fn is_wanted(&self, need: &CutoutNeed) -> bool {
        let mut state = self.lock();
        while state.is_held && state.is_wanted(need) {
            state = self.wait(state);
        }
        state.is_wanted(need)
    }
}

pub struct CutoutMaker {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl CutoutMaker {
    /// `on_change` зовётся с потока работника после каждого кадра и в конце работы.
    pub fn start(
        gpu: Gpu,
        neural: Neural,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("cutout-maker".into())
            .spawn(move || {
                while let Some((need, order)) = wait_for_work(&known) {
                    fulfil(&known, (&gpu, &neural), &need, order, &on_change);
                    on_change();
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Говорит, что нужно теперь, самое нужное первым. Прежние просьбы забываются, лишняя работа бросается;
    /// готовые кадры остаются на диске.
    pub fn want(&self, needs: Vec<CutoutNeed>, order: MakingOrder) {
        let mut state = self.shared.lock();
        if state.needs != needs || state.order != order {
            state.done.retain(|(known, _)| needs.contains(known));
            state.needs = needs;
            state.order = order;
            self.shared.changed.notify_all();
        }
    }

    /// Откладывает работу и возвращается к ней с того же места.
    pub fn hold(&self, is_held: bool) {
        let mut state = self.shared.lock();
        if state.is_held != is_held {
            state.is_held = is_held;
            self.shared.changed.notify_all();
        }
    }

    /// Забывает неудачу, чтобы попробовать ещё раз.
    pub fn retry(&self, cutout: &Cutout) {
        let mut state = self.shared.lock();
        let is_failure = |(need, outcome): &(CutoutNeed, Result<()>)| {
            outcome.is_err() && *need.cutout == *cutout
        };
        state.done.retain(|done| !is_failure(done));
        self.shared.changed.notify_all();
    }

    /// Растёт, когда готовых кадров прибавилось.
    pub fn edition(&self) -> u64 {
        self.shared.lock().edition
    }

    /// `None`: такую маску не просили.
    pub fn progress(&self, cutout: &Cutout) -> Option<CutoutProgress> {
        let state = self.shared.lock();
        let mut shares = Vec::new();
        // Предмет разрезанного клипа считают по частям: у человека это одна маска.
        for need in state.needs.iter().filter(|need| *need.cutout == *cutout) {
            shares.push(match state.outcome(need) {
                Some(Err(error)) => return Some(CutoutProgress::Failed(error.clone())),
                Some(Ok(())) => 1.0,
                None => {
                    let current = state.current.as_ref();
                    let current = current.filter(|(known, _)| known == need);
                    current.map_or(0.0, |(_, share)| *share)
                }
            });
        }
        if shares.is_empty() {
            return None;
        }
        let is_ready = shares.iter().all(|share| *share >= 1.0) && state.current.is_none();
        let whole = shares.iter().sum::<f32>() / shares.len() as f32;
        Some(if is_ready {
            CutoutProgress::Ready
        } else {
            CutoutProgress::Working(whole)
        })
    }
}

impl Drop for CutoutMaker {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток масок закончился паникой");
        }
    }
}

/// Ждёт следующую маску. `None` — пора закрываться.
fn wait_for_work(shared: &Shared) -> Option<(CutoutNeed, MakingOrder)> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        if let Some(need) = state.first()
            && !state.is_held
        {
            let need = need.clone();
            state.current = Some((need.clone(), 0.0));
            return Some((need, state.order));
        }
        state = shared.wait(state);
    }
}

fn fulfil(
    shared: &Shared,
    (gpu, neural): (&Gpu, &Neural),
    need: &CutoutNeed,
    order: MakingOrder,
    on_change: &dyn Fn(),
) {
    let report = |share: f32| {
        let mut state = shared.lock();
        state.current = Some((need.clone(), share));
        if state.told.is_none_or(|told| told.elapsed() >= NEWS_EVERY) {
            state.told = Some(Instant::now());
            state.edition += 1;
        }
        drop(state);
        on_change();
    };
    let watch = Watch {
        is_wanted: &|| shared.is_wanted(need),
        report: &report,
    };
    let crew = Networks {
        gpu,
        neural,
        cutout: &need.cutout,
        urgency: Urgency::Background,
    };
    let outcome = make(gpu, &crew, need, order, &watch);
    let mut state = shared.lock();
    state.current = None;
    state.edition += 1;
    if outcome == Err(EngineError::Cancelled) {
        return;
    }
    if let Err(error) = &outcome {
        eprintln!(
            "Маска для {} не вышла: {error}",
            need.cutout.source.display()
        );
    }
    state.done.push((need.clone(), outcome));
}

/// Досчитывает всё, чего не хватает, и только потом возвращается: в готовом файле маска обязана быть целой.
/// Маска, которая не вышла, — ошибка экспорта: без неё в кадр попал бы фон, который человек убрал.
pub fn make_now(
    gpu: &Gpu,
    neural: &Neural,
    needs: &[CutoutNeed],
    cancel: &AtomicBool,
    progress: &dyn Fn(f32),
) -> Result<()> {
    let count = needs.len() as f32;
    for (done, need) in needs.iter().enumerate() {
        let watch = Watch {
            is_wanted: &|| !cancel.load(Ordering::Relaxed),
            report: &|share| progress((done as f32 + share) / count),
        };
        let crew = Networks {
            gpu,
            neural,
            cutout: &need.cutout,
            urgency: Urgency::Interactive,
        };
        make(gpu, &crew, need, MakingOrder::Whole, &watch)?;
    }
    Ok(())
}

/// Чего из этого ещё нет на диске.
pub fn missing(needs: Vec<CutoutNeed>) -> Vec<CutoutNeed> {
    let is_ready = |need: &CutoutNeed| {
        let films = Films::of(&need.cutout).ok();
        let last = films.map(|films| films.fine.unwrap_or(films.rough));
        let film = last.as_deref().and_then(OpenFilm::open);
        film.is_some_and(|film| film.covers(need.span))
    };
    needs.into_iter().filter(|need| !is_ready(need)).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{Shelf, need},
        *,
    };
    use crate::test_support::range;

    #[test]
    fn a_more_needed_mask_overtakes_the_current_one() {
        let shelf = Shelf::new("queue");
        let [first, second] = [0.0, 1.0].map(|at| need(&shelf, at, range(0.0, 2.0)));
        let mut state = State {
            needs: vec![first.clone(), second.clone()],
            ..State::default()
        };
        assert!(state.is_wanted(&first) && !state.is_wanted(&second));
        // Человек взялся за вторую.
        state.needs.reverse();
        assert!(state.is_wanted(&second) && !state.is_wanted(&first));
        // Готовая и неудавшаяся очереди не держат.
        state.done.push((second.clone(), Ok(())));
        assert!(state.is_wanted(&first));
        state
            .done
            .push((first.clone(), Err(EngineError::NothingToTrack)));
        assert_eq!(state.first(), None);
        state.done.clear();
        state.is_closed = true;
        assert!(!state.is_wanted(&first) && !state.is_wanted(&second));
    }
}
