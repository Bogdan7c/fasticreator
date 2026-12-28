//! Время ядру говорят снаружи: сроки проверяются точно, а не «примерно через секунду».
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Который час, по обоим счётам сразу.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Идёт ровно и только вперёд. По нему считают аренды, вопросы и работы.
    pub running: Duration,
    /// Секунды от начала 1970 года. По ним считают сроки прав. Часы компьютера поправляют, и тогда этот счёт
    /// прыгает в обе стороны.
    pub unix_seconds: u64,
}

impl Now {
    /// Для тех, кто хранит время, а не счёт.
    pub(crate) fn calendar(self) -> Option<SystemTime> {
        UNIX_EPOCH.checked_add(Duration::from_secs(self.unix_seconds))
    }

    /// Время берут до замка, поэтому соседний поток может прийти с чуть более ранним: такое чтение отбрасывают
    /// целиком. Свежему верят во всём, даже если календарь пошёл назад: это поправили часы, и прежнее чтение было
    /// неверным.
    pub(crate) fn not_before(self, seen: Self) -> Self {
        if self.running < seen.running {
            seen
        } else {
            self
        }
    }
}

/// Часы. Их спрашивает владелец ядра, до своего замка.
pub trait Clock: Send + Sync {
    fn now(&self) -> Now;
}

/// Часы этого компьютера.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    started: Instant,
}

impl SystemClock {
    pub fn started_now() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Now {
        Now {
            running: self.started.elapsed(),
            // Который час, неизвестно. Пока часы не поправят, права со сроком не действуют.
            unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(u64::MAX, |since| since.as_secs()),
        }
    }
}
