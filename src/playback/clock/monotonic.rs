//! Инъецируемое монотонное время; ошибки источника не заменяются нулём.
use super::ClockError;
use std::time::{Duration, Instant};

/// Значение от одного неизменного origin. Реализация не владеет transport state.
pub trait MonotonicTime {
    fn now(&self) -> Result<Duration, ClockError>;
}

/// Системный источник использует monotonic Instant, а не календарные часы.
pub struct SystemMonotonicTime {
    origin: Instant,
}
impl Default for SystemMonotonicTime {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}
impl MonotonicTime for SystemMonotonicTime {
    fn now(&self) -> Result<Duration, ClockError> {
        Instant::now()
            .checked_duration_since(self.origin)
            .ok_or(ClockError::MonotonicRegression)
    }
}
