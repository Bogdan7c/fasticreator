//! Native использует Instant; headless тест инъецирует абсолютное monotonic time.
use crate::playback::clock::{ClockError, MonotonicTime};
use std::{sync::Arc, time::Duration};
#[derive(Clone)]
pub(super) struct HostTime {
    #[cfg(not(test))]
    origin: Arc<std::time::Instant>,
    #[cfg(test)]
    nanos: Arc<std::sync::atomic::AtomicU64>,
}
impl Default for HostTime {
    fn default() -> Self {
        Self {
            #[cfg(not(test))]
            origin: Arc::new(std::time::Instant::now()),
            #[cfg(test)]
            nanos: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }
}
impl MonotonicTime for HostTime {
    fn now(&self) -> Result<Duration, ClockError> {
        #[cfg(not(test))]
        {
            Ok(self.origin.elapsed())
        }
        #[cfg(test)]
        {
            Ok(Duration::from_nanos(
                self.nanos.load(std::sync::atomic::Ordering::Relaxed),
            ))
        }
    }
}
#[cfg(test)]
impl HostTime {
    pub(super) fn observe(&self, seconds: f64) {
        self.nanos.store(
            Duration::try_from_secs_f64(seconds)
                .expect("finite headless time")
                .as_nanos()
                .try_into()
                .expect("headless time range"),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}
