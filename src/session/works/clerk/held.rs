//! Придержанные просьбы: проверка отпускает их, когда окно уже свёрнуто. Иначе быстрая работа кончилась бы раньше, чем кадры, и проверять было бы нечего.
use std::{
    sync::{Arc, Condvar, Mutex, PoisonError},
    time::Duration,
};

/// Дольше этого не держат: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Копия — те же ворота.
#[derive(Clone, Default)]
pub(super) struct Held(Arc<(Mutex<bool>, Condvar)>);

impl Held {
    pub fn holds(&self, is_held: bool) {
        let (now, moved) = &*self.0;
        *now.lock().unwrap_or_else(PoisonError::into_inner) = is_held;
        moved.notify_all();
    }

    /// Ждёт, пока держат.
    pub fn pass(&self) {
        let (now, moved) = &*self.0;
        let now = now.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = moved.wait_timeout_while(now, PATIENCE, |is_held| *is_held);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }
}
