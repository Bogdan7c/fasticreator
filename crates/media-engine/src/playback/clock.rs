//! Часы проигрывания. Главный источник — звуковая карта: ухо замечает сбой звука раньше,
//! чем глаз замечает пропущенный кадр. Без карты и на перемотке часы идут по системе.
use crate::time::MediaTime;
use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Звук ещё не начал звучать.
const NOT_STARTED: i64 = i64::MIN;
/// Отклонение, при котором часы переставляются сразу: звук прерывался.
const RESYNC_NANOS: i64 = 50_000_000;
/// Доля отклонения, на которую часы подстраиваются за один вызов карты: сглаживает дрожь.
const SMOOTHING: i64 = 16;

/// Связь звуковой карты с системным временем. Карта пишет одно число, остальные читают
/// без блокировок: поток звука не имеет права ждать.
#[derive(Debug)]
pub(super) struct AudioClock {
    base: Instant,
    /// Системное время минус сыгранное картой от старта, в наносекундах.
    offset: AtomicI64,
    /// Сколько раз часы переставляли сразу и на сколько в последний раз. Читает поток звука: карте рассказывать некогда.
    jumps: AtomicU64,
    last_jump: AtomicI64,
}

impl AudioClock {
    pub(super) fn new() -> Self {
        Self {
            base: Instant::now(),
            offset: AtomicI64::new(NOT_STARTED),
            jumps: AtomicU64::new(0),
            last_jump: AtomicI64::new(0),
        }
    }

    pub(super) fn reset(&self) {
        self.offset.store(NOT_STARTED, Ordering::Release);
    }

    /// Карта сообщает: звук, до которого от старта сыграно `played`, прозвучит через
    /// `latency` после `now`.
    pub(super) fn report(&self, played: Duration, now: Instant, latency: Duration) {
        let heard = now.saturating_duration_since(self.base) + latency;
        let measured = heard.as_nanos() as i64 - played.as_nanos() as i64;
        let known = self.offset.load(Ordering::Relaxed);
        let error = measured.saturating_sub(known);
        let updated = if known == NOT_STARTED {
            measured
        } else if error.abs() > RESYNC_NANOS {
            self.last_jump.store(error, Ordering::Relaxed);
            self.jumps.fetch_add(1, Ordering::Release);
            measured
        } else {
            known + error / SMOOTHING
        };
        self.offset.store(updated, Ordering::Release);
    }

    /// Сколько раз часы переставили разом и на сколько наносекунд в последний раз: больше нуля — время отступило.
    pub(super) fn jumps(&self) -> (u64, i64) {
        let jumps = self.jumps.load(Ordering::Acquire);
        (jumps, self.last_jump.load(Ordering::Relaxed))
    }

    /// Когда карта доиграет до `played` от старта. `None` — первый отсчёт ещё не дошёл до динамика.
    fn reaches(&self, played: Duration) -> Option<Instant> {
        let offset = self.offset.load(Ordering::Acquire);
        if offset == NOT_STARTED {
            return None;
        }
        let since_base = offset.checked_add(i64::try_from(played.as_nanos()).ok()?)?;
        // Раньше самих часов карта не играла.
        self.base
            .checked_add(Duration::from_nanos(u64::try_from(since_base).ok()?))
    }

    /// Сколько прозвучало от старта. Пока первый отсчёт не дошёл до динамика — нисколько.
    fn played(&self, now: Instant) -> Duration {
        let offset = self.offset.load(Ordering::Acquire);
        if offset == NOT_STARTED {
            return Duration::ZERO;
        }
        let passed = now.saturating_duration_since(self.base).as_nanos() as i64;
        Duration::from_nanos(u64::try_from(passed - offset).unwrap_or(0))
    }
}

#[derive(Clone, Debug)]
pub(super) enum Clock {
    Sound {
        from: MediaTime,
        clock: Arc<AudioClock>,
        /// Секунд монтажа за секунду; отрицательная скорость идёт назад.
        rate: f64,
    },
    System {
        from: MediaTime,
        started: Instant,
        rate: f64,
    },
}

impl Clock {
    pub(super) fn position(&self, now: Instant) -> MediaTime {
        let (Self::Sound { from, rate, .. } | Self::System { from, rate, .. }) = self;
        let passed = self.played(now).as_secs_f64() * rate;
        from.saturating_add(MediaTime::from_secs_f64(passed))
    }

    /// Когда часы покажут `at`. `None` — этого места в игре не будет или часы ещё стоят.
    pub(super) fn reaches(&self, at: MediaTime) -> Option<Instant> {
        let (Self::Sound { from, rate, .. } | Self::System { from, rate, .. }) = self;
        let passed = at.saturating_sub(*from).as_secs_f64() / rate;
        let passed = Duration::try_from_secs_f64(passed).ok()?;
        match self {
            Self::Sound { clock, .. } => clock.reaches(passed),
            Self::System { started, .. } => started.checked_add(passed),
        }
    }

    /// Перестановки часов звука, как в [`AudioClock::jumps`]. Системные часы не прыгают.
    pub(super) fn jumps(&self) -> (u64, i64) {
        match self {
            Self::Sound { clock, .. } => clock.jumps(),
            Self::System { .. } => (0, 0),
        }
    }

    /// Сколько длится игра от старта, на какой бы скорости она ни шла.
    pub(super) fn played(&self, now: Instant) -> Duration {
        match self {
            Self::Sound { clock, .. } => clock.played(now),
            Self::System { started, .. } => now.saturating_duration_since(*started),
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
            rate: 1.0,
        };
        let backward = Clock::Sound {
            from,
            clock: audio.clone(),
            rate: -2.0,
        };
        let after = |milliseconds| start + Duration::from_millis(milliseconds);
        assert_eq!(clock.position(after(30)), from);
        // Старт прозвучит через 20 мс: до этого время не идёт.
        audio.report(Duration::ZERO, after(100), Duration::from_millis(20));
        assert_eq!(clock.position(after(110)), from);
        let close = |at: MediaTime, seconds: f64| {
            assert!((at.as_secs_f64() - seconds).abs() < 1e-3, "{at:?}");
        };
        close(clock.position(after(220)), 5.1);
        close(backward.position(after(220)), 4.8);
        // Мгновение кадра — обратный ход к месту: по нему видно, успел ли кадр.
        let due = clock.reaches(MediaTime::from_secs_f64(5.1)).unwrap();
        assert!(
            due.saturating_duration_since(after(220)) < Duration::from_micros(1),
            "{due:?}"
        );
        assert!(
            after(220).saturating_duration_since(due) < Duration::from_micros(1),
            "{due:?}"
        );
        assert_eq!(
            clock.reaches(MediaTime::from_secs_f64(4.0)),
            None,
            "это место уже позади"
        );
        assert_eq!(audio.jumps().0, 0);
        // Карта молчала 100 мс: часы отступают вместе со звуком.
        audio.report(
            Duration::from_millis(100),
            after(300),
            Duration::from_millis(20),
        );
        close(clock.position(after(320)), 5.1);
        assert_eq!(audio.jumps(), (1, 100_000_000));
    }
}
