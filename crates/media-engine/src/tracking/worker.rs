//! Трекинг в своём потоке. Окно заказывает, спрашивает, как дела, и никогда не ждёт.
use super::{Sighting, TrackOrder, track};
use crate::error::{EngineError, Result};
use gpu::Gpu;
use neural::Neural;
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
};

/// Как идёт один заказ.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackingProgress {
    /// Всё, что найдено к этому времени, по порядку времени файла.
    pub sightings: Vec<Sighting>,
    /// Готовая доля, от нуля до единицы.
    pub share: f32,
    /// `None` — ещё считается или ждёт очереди.
    pub outcome: Option<Result<()>>,
}

struct Job {
    number: u64,
    order: TrackOrder,
    /// Кадры после рамки и до неё: вторые приходят от поздних к ранним.
    later: Vec<Sighting>,
    earlier: Vec<Sighting>,
    share: f32,
    outcome: Option<Result<()>>,
}

impl Job {
    fn progress(&self) -> TrackingProgress {
        let earlier = self.earlier.iter().rev();
        TrackingProgress {
            sightings: earlier.chain(&self.later).copied().collect(),
            share: self.share,
            outcome: self.outcome.clone(),
        }
    }
}

#[derive(Default)]
struct State {
    /// Заказы по порядку. Законченный лежит, пока за ним не придут.
    jobs: VecDeque<Job>,
    is_closed: bool,
}

impl State {
    fn job(&mut self, number: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.number == number)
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

pub struct Tracker {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Tracker {
    /// `on_change` зовётся с потока работника после каждого кадра и в конце заказа.
    pub fn start(
        gpu: Gpu,
        neural: Neural,
        on_change: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("tracker".into())
            .spawn(move || {
                while let Some((number, order)) = wait_for_work(&known) {
                    fulfil(&known, &gpu, &neural, number, &order, &on_change);
                    on_change();
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Ставит заказ в очередь. Номер выбирает заказчик; прежний заказ с этим номером отменяется.
    pub fn order(&self, number: u64, order: TrackOrder) {
        let mut state = self.shared.lock();
        state.jobs.retain(|job| job.number != number);
        state.jobs.push_back(Job {
            number,
            order,
            later: Vec::new(),
            earlier: Vec::new(),
            share: 0.0,
            outcome: None,
        });
        self.shared.changed.notify_all();
    }

    /// Забывает заказ. Если он считается, работа прекратится на ближайшем кадре.
    pub fn forget(&self, number: u64) {
        self.shared.lock().jobs.retain(|job| job.number != number);
    }

    /// `None` — такого заказа нет.
    pub fn progress(&self, number: u64) -> Option<TrackingProgress> {
        self.shared.lock().job(number).map(|job| job.progress())
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток трекинга закончился паникой");
        }
    }
}

/// Ждёт следующий заказ. `None` — пора закрываться.
fn wait_for_work(shared: &Shared) -> Option<(u64, TrackOrder)> {
    let mut state = shared.lock();
    loop {
        if state.is_closed {
            return None;
        }
        let mut waiting = state.jobs.iter().filter(|job| job.outcome.is_none());
        if let Some(job) = waiting.next() {
            return Some((job.number, job.order.clone()));
        }
        state = shared
            .changed
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn fulfil(
    shared: &Shared,
    gpu: &Gpu,
    neural: &Neural,
    number: u64,
    order: &TrackOrder,
    on_change: &dyn Fn(),
) {
    // Под тем же номером мог появиться уже другой заказ.
    let is_wanted = || {
        let mut state = shared.lock();
        !state.is_closed && state.job(number).is_some_and(|job| job.order == *order)
    };
    let mut report = |sighting: Sighting, share: f32| {
        let mut state = shared.lock();
        let Some(job) = state.job(number).filter(|job| job.order == *order) else {
            return;
        };
        job.share = share;
        // Первым всегда приходит кадр с рамкой: всё, что раньше него, — путь назад.
        let is_earlier = job
            .later
            .first()
            .is_some_and(|seed| sighting.from < seed.from);
        let way = if is_earlier {
            &mut job.earlier
        } else {
            &mut job.later
        };
        way.push(sighting);
        drop(state);
        on_change();
    };
    let outcome = track(gpu, neural, order, &is_wanted, &mut report);
    if let Err(error) = &outcome
        && *error != EngineError::Cancelled
    {
        eprintln!("Предмет в {} не отслежен: {error}", order.file.display());
    }
    let mut state = shared.lock();
    if let Some(job) = state.job(number).filter(|job| job.order == *order) {
        job.outcome = Some(outcome);
    }
}
