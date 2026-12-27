//! Время ядру говорят снаружи: сроки проверяются точно, а не «примерно через секунду».
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Который час, по обоим счётам сразу.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// Идёт ровно и только вперёд. По нему считают аренды, вопросы и работы.
    pub running: Duration,
    /// Секунды от начала 1970 года. По ним считают сроки прав.
    pub unix_seconds: u64,
}

impl Now {
    /// Время берут до замка, поэтому соседний поток может прийти с чуть более ранним. Назад не идём: иначе
    /// ожил бы уже снятый срок.
    pub(crate) fn not_before(self, seen: Self) -> Self {
        Self {
            running: self.running.max(seen.running),
            unix_seconds: self.unix_seconds.max(seen.unix_seconds),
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
            // Часы, застрявшие до 1970 года, не продлевают права: все права со сроком считаются
            // закончившимися.
            unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(u64::MAX, |since| since.as_secs()),
        }
    }
}
