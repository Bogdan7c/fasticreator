//! Как быстро эта видеокарта прибавляет детали: меряет служба, а сколько осталось ждать, говорит окно.
use super::stopwatch::Timing;
use crate::engine::detail_pace::DetailPace;
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Копия указывает на тот же замер. Без окна его не ведут: рассказывать некому.
#[derive(Clone, Default)]
pub struct KnownDetailPace(Arc<Mutex<Option<DetailPace>>>);

impl KnownDetailPace {
    fn known(&self) -> MutexGuard<'_, Option<DetailPace>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Прежний замер этой видеокарты.
    pub fn begins_with(&self, pace: DetailPace) {
        *self.known() = Some(pace);
    }

    /// Кусок готов: `effort` — его труд.
    pub(super) fn learn(&self, effort: f64, timing: Timing) {
        if let Some(pace) = &mut *self.known() {
            pace.learn(effort, timing.work, timing.start);
        }
    }

    /// Первый же кусок говорит о скорости ещё до того, как кончится.
    pub fn guess(&self, effort: f64, timing: Timing) {
        if let Some(pace) = &mut *self.known() {
            pace.guess(effort, timing.work, timing.start);
        }
    }

    /// Сколько займут `parts` кусков, в каждом труд `effort`. `None` — ещё не мерили.
    pub fn wait(&self, effort: f64, parts: f64) -> Option<Duration> {
        self.known().as_ref()?.wait(effort, parts)
    }
}
