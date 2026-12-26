//! Край звука. Волна, оборванная или начатая посреди размаха, щёлкает; короткий спад это убирает.
use std::time::Duration;

/// За сколько звук нарастает или стихает там, где он начинается или обрывается посреди волны.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoftEdge(Duration);

impl SoftEdge {
    /// Резкий край: звук начинается и обрывается как есть.
    pub const NONE: Self = Self(Duration::ZERO);
    /// Длиннее это уже слышимое затухание: пауза и прыжок стали бы вялыми.
    pub const LONGEST: Duration = Duration::from_millis(100);

    /// Слишком большая длина прижимается к [`Self::LONGEST`].
    pub fn new(length: Duration) -> Self {
        Self(length.min(Self::LONGEST))
    }

    pub const fn length(self) -> Duration {
        self.0
    }

    pub(crate) fn frames(self, sample_rate: u32) -> usize {
        (self.0.as_secs_f64() * f64::from(sample_rate)).round() as usize
    }
}

impl Default for SoftEdge {
    /// Щелчка уже нет, а спада ещё не слышно.
    fn default() -> Self {
        Self(Duration::from_millis(5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_is_kept_within_reason_and_counted_in_samples() {
        assert_eq!(SoftEdge::default().frames(48_000), 240);
        assert_eq!(SoftEdge::NONE.frames(48_000), 0);
        let endless = SoftEdge::new(Duration::from_secs(60));
        assert_eq!(endless.length(), SoftEdge::LONGEST);
    }
}
