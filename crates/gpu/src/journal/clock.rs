//! Часы видеокарты в журнале. Время проходов ложится туда тактами самой карты, переведёнными в наносекунды, а
//! рядом лежат сверки с часами процессора и их погрешность: перевод делает тот, кто читает.
use crate::clock::{ClockMatch, DRIFT_PARTS_PER_MILLION, TickScale};
use std::num::NonZeroUsize;
use trace::{
    ClockJumped, ClockSample, DeviceClock, DeviceClockId, DeviceClockSpec, Label, Level, Recorder,
    Stamp, Subsystem,
};

/// Имя этих часов в журнале.
pub(super) static CARD_CLOCK: Label = Label::new(Subsystem::Card, Level::Telemetry, "card.clock");

/// Сверяют не чаще десяти раз в секунду, поэтому столько хватает больше чем на полторы минуты. Подробных записей за
/// такое время не помнят и сами кольца; старше — переводится грубее и говорит об этом. Предел памяти, а не выбор
/// человека: 32 килобайта на видеокарту.
const SAMPLES_KEPT: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

/// Что известно о мгновении видеокарты.
#[derive(Clone, Copy)]
pub(crate) enum Sight {
    /// Такт и то же мгновение на часах процессора.
    Matched(ClockMatch),
    /// Один такт: сводить часы этот драйвер не умеет, и место таких записей на общей шкале останется неизвестным.
    TickOnly(u64),
}

impl Sight {
    const fn tick(self) -> u64 {
        match self {
            Self::Matched(known) => known.tick,
            Self::TickOnly(tick) => tick,
        }
    }
}

/// Такт и его место на шкале журнала. Такты бывают короче 64 битов, поэтому соседние считаются от него.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardTime {
    clock: DeviceClockId,
    tick: u64,
    nanoseconds: i64,
}

impl CardTime {
    fn at(self, scale: TickScale, tick: u64) -> i64 {
        let passed = scale.nanoseconds(scale.distance(self.tick, tick));
        self.nanoseconds.saturating_add(passed.round() as i64)
    }

    pub(crate) fn stamp(self, scale: TickScale, tick: u64) -> Stamp {
        self.clock.stamp(self.at(scale, tick))
    }
}

/// Часы, которыми сейчас подписывают проходы.
pub(crate) struct JournalClock {
    clock: DeviceClock,
    time: CardTime,
}

impl JournalClock {
    /// Заводит часы, чей ноль стоит на этом такте. `None` — часов в журнале уже столько, сколько он различает.
    fn open(recorder: &Recorder, sight: Sight) -> Option<Self> {
        let clock = recorder
            .device_clock(DeviceClockSpec {
                name: &CARD_CLOCK,
                drift_parts_per_million: DRIFT_PARTS_PER_MILLION,
                samples_kept: SAMPLES_KEPT,
            })
            .ok()?;
        let time = CardTime {
            clock: clock.id(),
            tick: sight.tick(),
            nanoseconds: 0,
        };
        let mut opened = Self { clock, time };
        // Первую сверку сравнивать не с чем, и отказать ей часы не могут.
        opened.note(recorder, sight, time.nanoseconds).ok()?;
        Some(opened)
    }

    fn note(
        &mut self,
        recorder: &Recorder,
        sight: Sight,
        nanoseconds: i64,
    ) -> Result<(), ClockJumped> {
        let Sight::Matched(known) = sight else {
            return Ok(());
        };
        self.clock.compare(ClockSample {
            device_nanoseconds: nanoseconds,
            processor: recorder.moment(known.at),
            error: known.uncertainty,
        })
    }

    /// Передаёт журналу свежую сверку. Часы прыгнули — дальше идут новые: прежние записи остаются при своих сверках.
    pub(crate) fn follow(
        known: &mut Option<Self>,
        recorder: &Recorder,
        scale: TickScale,
        sight: Sight,
    ) -> Option<CardTime> {
        let is_steady = known.as_mut().is_some_and(|own| {
            let is_news = matches!(sight, Sight::Matched(_)) && sight.tick() != own.time.tick;
            if !is_news {
                return true;
            }
            let nanoseconds = own.time.at(scale, sight.tick());
            let is_accepted = own.note(recorder, sight, nanoseconds).is_ok();
            if is_accepted {
                own.time = CardTime {
                    tick: sight.tick(),
                    nanoseconds,
                    ..own.time
                };
            }
            is_accepted
        });
        if !is_steady {
            *known = Self::open(recorder, sight);
        }
        known.as_ref().map(|own| own.time)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use trace::Limits;

    fn recorder() -> Recorder {
        let records_per_thread = NonZeroUsize::new(16).unwrap();
        Recorder::new(Limits {
            memory_bytes: Limits::memory_for(1, records_per_thread),
            records_per_thread,
        })
        .unwrap()
    }

    fn matched(tick: u64, at: Instant) -> Sight {
        Sight::Matched(ClockMatch {
            tick,
            at,
            uncertainty: Duration::from_micros(2),
        })
    }

    /// Такт 36 битов короче суток: счётчик проходит через ноль, а время в журнале идёт дальше.
    #[test]
    fn the_time_goes_on_through_the_wrap_and_names_its_error() {
        let recorder = recorder();
        let scale = TickScale::new(10.0, 36).unwrap();
        let start = Instant::now();
        let last = (1u64 << 36) - 1;
        let mut clock = None;
        let first = JournalClock::follow(&mut clock, &recorder, scale, matched(last, start));
        // Через миллисекунду счётчик уже начал с нуля.
        let later = start + Duration::from_millis(1);
        let second = JournalClock::follow(&mut clock, &recorder, scale, matched(99_999, later));
        assert_eq!(first.unwrap().clock, second.unwrap().clock, "часы те же");
        let stamp = second.unwrap().stamp(scale, 99_999 + 50_000);
        let found = recorder.clock_book().on_processor(stamp).unwrap();
        let expected = recorder.moment(later + Duration::from_micros(500));
        assert_eq!(found.moment, expected);
        // Погрешность самой сверки и сто миллионных долей хода.
        assert_eq!(found.error, Duration::from_nanos(2_051));
    }

    #[test]
    fn a_jump_starts_new_clocks_and_leaves_the_old_records_in_place() {
        let recorder = recorder();
        let scale = TickScale::new(1.0, 64).unwrap();
        let start = Instant::now();
        let mut clock = None;
        let mut follow = |tick, at| {
            JournalClock::follow(&mut clock, &recorder, scale, matched(tick, at)).unwrap()
        };
        let before = follow(5_000_000, start);
        let old = before.stamp(scale, 5_000_400);
        // Прошла секунда, а счётчик видеокарты начался заново.
        let later = start + Duration::from_secs(1);
        let after = follow(1_000, later);
        assert_ne!(before.clock, after.clock);
        let book = recorder.clock_book();
        let at = |stamp| book.on_processor(stamp).unwrap().moment;
        let moved = |from: Instant| recorder.moment(from + Duration::from_nanos(400));
        assert_eq!(at(old), moved(start));
        assert_eq!(at(after.stamp(scale, 1_400)), moved(later));
        assert_eq!(book.histories().count(), 2);
    }

    #[test]
    fn a_driver_without_common_clocks_leaves_the_place_unknown() {
        let recorder = recorder();
        let scale = TickScale::new(1.0, 64).unwrap();
        let mut clock = None;
        let time = JournalClock::follow(&mut clock, &recorder, scale, Sight::TickOnly(700));
        let [begin, end] = [900, 1_900].map(|tick| time.unwrap().stamp(scale, tick));
        assert_eq!(recorder.clock_book().on_processor(begin), None);
        assert_eq!(end.nanoseconds - begin.nanoseconds, 1_000, "длина известна");
    }
}
