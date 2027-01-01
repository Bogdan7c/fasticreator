//! Помощник для проверок: события придумывает тест.
use super::{
    process::{Minder, Stop, Wish},
    task::CacheTask,
};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

#[derive(Debug, Clone, PartialEq)]
pub enum CacheEvent {
    /// Доля готового от 0 до 1.
    Progress(f32),
    Ended(Result<(), Stop>),
}

#[derive(Default)]
pub struct FakeState {
    pub started: Vec<CacheTask>,
    pub events: Vec<CacheEvent>,
    /// Чем кончается любое дело, пока проверка ничего не придумала. `None` — ничем: ждут её слова.
    pub always: Option<Result<(), Stop>>,
    pub is_held: bool,
    pub dropped: usize,
    /// Дело начато, и конца ему ещё не сказали.
    pub is_busy: bool,
}

/// Копия указывает на ту же работу: одна у приложения, другая у теста.
#[derive(Clone, Default)]
pub struct FakeMaker(Arc<Mutex<FakeState>>);

impl FakeMaker {
    /// С любым делом справляется сразу.
    pub fn obedient() -> Self {
        let maker = Self::default();
        maker.state().always = Some(Ok(()));
        maker
    }

    fn begin(&self, task: CacheTask) {
        let mut state = self.state();
        state.started.push(task);
        state.is_busy = true;
    }

    /// Следующее, что придумала проверка.
    fn next(&self) -> Option<CacheEvent> {
        let mut state = self.state();
        let event = (!state.events.is_empty()).then(|| state.events.remove(0));
        let event = event.or_else(|| state.always.clone().map(CacheEvent::Ended));
        state.is_busy &= !matches!(event, Some(CacheEvent::Ended(_)));
        event
    }

    fn drops(&self) {
        let mut state = self.state();
        state.dropped += 1;
        state.is_busy = false;
    }

    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        // Упавшая проверка должна рассказать о себе, а не оборвать все остальные: брошенная работа спрашивает состояние и из `Drop`.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Делает дело, как велит проверка, и ждёт его здесь же.
    pub fn make(
        &self,
        task: &CacheTask,
        minder: &dyn Minder,
        say: &mut dyn FnMut(f32),
    ) -> Result<(), Stop> {
        self.begin(task.clone());
        loop {
            let wish = minder.wish();
            if wish == Wish::Leave {
                self.drops();
                return Err(Stop::Cancelled);
            }
            self.state().is_held = wish == Wish::Hold;
            match self.next() {
                Some(CacheEvent::Progress(done)) => say(done),
                Some(CacheEvent::Ended(outcome)) => return outcome,
                None if wish == Wish::Hold => minder.rests(),
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }
}
