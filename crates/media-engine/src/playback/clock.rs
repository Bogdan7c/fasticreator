//! Часы проигрывания. Главный источник — звуковая карта: ухо замечает сбой звука раньше,
//! чем глаз замечает пропущенный кадр. Без карты и на перемотке часы идут по системе.
use crate::time::MediaTime;
use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

/// Звук ещё не начал звучать.
const NOT_STARTED: i64 = i64::MIN;
/// Отклонение, при котором часы переставляются сразу: звук прерывался.
const RESYNC_NANOS: i64 = 50_000_000;
/// Доля отклонения, на которую часы подстраиваются за один вызов карты: сглаживает дрожь.
const SMOOTHING: i64 = 16;

fn to_nanos(at: MediaTime) -> i64 {
    (at.as_secs_f64() * 1e9) as i64
}

fn from_nanos(nanos: i64) -> MediaTime {
    MediaTime::from_secs_f64(nanos as f64 / 1e9)
}

/// Связь звуковой карты с системным временем. Карта пишет одно число, остальные читают
/// без блокировок: поток звука не имеет права ждать.
#[derive(Debug)]
pub(super) struct AudioClock {
    base: Instant,
    /// Системное время минус время монтажа, в наносекундах.
    offset: AtomicI64,
}

impl AudioClock {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            offset: AtomicI64::new(NOT_STARTED),
        }
    }

    pub(super) fn reset(&self) {
        self.offset.store(NOT_STARTED, Ordering::Release);
    }

    /// Карта сообщает: момент `media` прозвучит через `latency` после `now`.
    pub(super) fn report(&self, media: MediaTime, now: Instant, latency: Duration) {
        let heard = now.saturating_duration_since(self.base) + latency;
        let measured = heard.as_nanos() as i64 - to_nanos(media);
        let known = self.offset.load(Ordering::Relaxed);
        let error = measured.saturating_sub(known);
        let updated = if known == NOT_STARTED || error.abs() > RESYNC_NANOS {
            measured
        } else {
            known + error / SMOOTHING
        };
        self.offset.store(updated, Ordering::Release);
    }

    fn position(&self, now: Instant) -> Option<MediaTime> {
        let offset = self.offset.load(Ordering::Acquire);
        (offset != NOT_STARTED).then(|| {
            from_nanos(now.saturating_duration_since(self.base).as_nanos() as i64 - offset)
        })
    }
}

#[derive(Clone, Debug)]
pub(super) enum Clock {
    Sound {
        from: MediaTime,
        clock: Arc<AudioClock>,
    },
    System {
        from: MediaTime,
        started: Instant,
        /// Секунд монтажа за секунду; отрицательная скорость идёт назад.
        rate: f64,
    },
}

impl Clock {
    pub(super) fn position(&self, now: Instant) -> MediaTime {
        match self {
            // Пока первый отсчёт не дошёл до динамика, время стоит на старте.
            Self::Sound { from, clock } => clock.position(now).unwrap_or(*from).max(*from),
            Self::System {
                from,
                started,
                rate,
            } => {
                let passed = now.saturating_duration_since(*started).as_secs_f64() * rate;
                from.saturating_add(MediaTime::from_secs_f64(passed))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_clock_waits_for_the_speaker_and_recovers_after_a_gap() {
        let audio = Arc::new(AudioClock::new());
        let start = audio.base;
        let from = MediaTime::from_secs_f64(5.0);
        let clock = Clock::Sound {
            from,
            clock: audio.clone(),
        };
        let after = |milliseconds| start + Duration::from_millis(milliseconds);
        assert_eq!(clock.position(after(30)), from);
        // Старт прозвучит через 20 мс: до этого время не идёт.
        audio.report(from, after(100), Duration::from_millis(20));
        assert_eq!(clock.position(after(110)), from);
        let close = |at: MediaTime, seconds: f64| {
            assert!((at.as_secs_f64() - seconds).abs() < 1e-3, "{at:?}");
        };
        close(clock.position(after(220)), 5.1);
        // Карта молчала 100 мс: часы отступают вместе со звуком.
        audio.report(
            MediaTime::from_secs_f64(5.1),
            after(300),
            Duration::from_millis(20),
        );
        close(clock.position(after(320)), 5.1);
    }
}
