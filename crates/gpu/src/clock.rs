//! Часы видеокарты: такты в миллисекунды и на шкалу процессора.
//!
//! Такты бывают короче 64 битов и по кругу начинаются с нуля, поэтому расстояние между отметками
//! считается только здесь. Место на шкале процессора известно, если драйвер умеет сводить часы;
//! не умеет — ответ «неизвестно», а не догадка.
use crate::{
    device::Device,
    error::{GpuError, Result, Stage},
    journal::{CardTime, JournalClock, Sight},
};
use ash::{ext, khr, vk};
use std::{
    ffi::CStr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Насколько часы видеокарты и процессора могут разойтись после сверки: сто миллионных долей — обычный предел
/// кварца. Свойство железа, а не выбор человека.
pub(crate) const DRIFT_PARTS_PER_MILLION: u32 = 100;
const DRIFT: f64 = DRIFT_PARTS_PER_MILLION as f64 / 1e6;
/// Как часто сверять заново: за это время расхождение не успевает превысить десяток микросекунд.
const FRESH: Duration = Duration::from_millis(100);
/// Сверка тем точнее, чем короче вызов драйвера: берём самую короткую из нескольких.
const TRIES: usize = 3;

/// Как читать такты одной полосы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TickScale {
    /// Сколько наносекунд длится такт.
    period: f64,
    /// Сколько младших битов отметки настоящие.
    bits: u32,
}

impl TickScale {
    /// `None`: очередь этой полосы отметок времени не ставит.
    pub(crate) fn new(period: f32, valid_bits: u32) -> Option<Self> {
        let bits = valid_bits.min(u64::BITS);
        (bits > 0 && period > 0.0).then(|| Self {
            period: f64::from(period),
            bits,
        })
    }

    /// Шкала, на которой верны отметки обеих полос.
    pub(crate) fn common(self, other: Self) -> Self {
        Self {
            bits: self.bits.min(other.bits),
            ..self
        }
    }

    /// Сколько тактов от `from` до `to`; раньше `from` — отрицательное число. Из двух путей по кругу
    /// берётся короткий, поэтому переход счётчика через ноль расстояния не портит.
    pub(crate) fn distance(self, from: u64, to: u64) -> i64 {
        let unused = u64::BITS - self.bits;
        (to.wrapping_sub(from) << unused).cast_signed() >> unused
    }

    /// Сколько наносекунд занимает столько тактов.
    pub(crate) fn nanoseconds(self, ticks: i64) -> f64 {
        ticks as f64 * self.period
    }

    pub(crate) fn duration(self, ticks: i64) -> Duration {
        Duration::from_nanos(self.nanoseconds(ticks.max(0)) as u64)
    }
}

/// Один и тот же миг на обоих часах.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClockMatch {
    pub(crate) tick: u64,
    pub(crate) at: Instant,
    /// Насколько `at` может ошибаться.
    pub(crate) uncertainty: Duration,
}

/// Миг видеокарты по часам процессора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardMoment {
    pub at: Instant,
    /// Настоящий миг не дальше этого от `at`.
    pub uncertainty: Duration,
}

impl ClockMatch {
    /// `None`: такой миг часами процессора не выразить.
    pub(crate) fn moment(&self, scale: TickScale, tick: u64) -> Option<CardMoment> {
        let nanoseconds = scale.nanoseconds(scale.distance(self.tick, tick));
        let distance = Duration::from_nanos(nanoseconds.abs() as u64);
        let at = if nanoseconds < 0.0 {
            self.at.checked_sub(distance)
        } else {
            self.at.checked_add(distance)
        };
        Some(CardMoment {
            at: at?,
            uncertainty: self.uncertainty + distance.mul_f64(DRIFT),
        })
    }
}

/// Расширение, которое сводит часы. Новое имя и прежнее делают одно и то же.
pub(crate) enum Calibrator {
    Khr(khr::calibrated_timestamps::Device),
    Ext(ext::calibrated_timestamps::Device),
}

/// Каким расширением карта сводит часы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Calibration {
    Khr,
    Ext,
}

impl Calibration {
    /// `None`: драйвер о связи часов ничего не знает.
    pub(crate) fn offered(
        entry: &ash::Entry,
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        has: impl Fn(&CStr) -> bool,
    ) -> Option<Self> {
        let found = [Self::Khr, Self::Ext]
            .into_iter()
            .find(|kind| has(kind.name()))?;
        // SAFETY: расширение есть у этой видеокарты, она получена от этого же экземпляра.
        let domains = unsafe {
            match found {
                Self::Khr => khr::calibrated_timestamps::Instance::new(entry, instance)
                    .get_physical_device_calibrateable_time_domains(physical),
                Self::Ext => ext::calibrated_timestamps::Instance::new(entry, instance)
                    .get_physical_device_calibrateable_time_domains(physical),
            }
        };
        // Отказ здесь значит то же, что и отсутствие расширения: связь часов неизвестна.
        domains
            .is_ok_and(|domains| domains.contains(&vk::TimeDomainKHR::DEVICE))
            .then_some(found)
    }

    pub(crate) const fn name(self) -> &'static CStr {
        match self {
            Self::Khr => khr::calibrated_timestamps::NAME,
            Self::Ext => ext::calibrated_timestamps::NAME,
        }
    }

    pub(crate) fn open(self, instance: &ash::Instance, device: &ash::Device) -> Calibrator {
        match self {
            Self::Khr => Calibrator::Khr(khr::calibrated_timestamps::Device::new(instance, device)),
            Self::Ext => Calibrator::Ext(ext::calibrated_timestamps::Device::new(instance, device)),
        }
    }
}

impl Calibrator {
    /// Который сейчас такт у видеокарты.
    fn tick(&self) -> Result<u64> {
        const STAGE: &str = "сверка часов видеокарты";
        let info =
            [vk::CalibratedTimestampInfoKHR::default().time_domain(vk::TimeDomainKHR::DEVICE)];
        // SAFETY: расширение включено, а его часы видеокарты проверены при открытии.
        let answer = unsafe {
            match self {
                Self::Khr(functions) => functions.get_calibrated_timestamps(&info),
                Self::Ext(functions) => functions.get_calibrated_timestamps(&info),
            }
        };
        let (ticks, _) = answer.stage(STAGE)?;
        ticks
            .first()
            .copied()
            .ok_or_else(|| GpuError::failed(STAGE, "пустой ответ"))
    }

    /// Миг видеокарты лежит между двумя мигами процессора, поэтому ошибка известна точно: половина промежутка.
    fn compare(&self) -> Result<ClockMatch> {
        let mut best: Option<ClockMatch> = None;
        for _ in 0..TRIES {
            let before = Instant::now();
            let tick = self.tick()?;
            let uncertainty = before.elapsed() / 2;
            if best.is_none_or(|best| uncertainty < best.uncertainty) {
                best = Some(ClockMatch {
                    tick,
                    at: before + uncertainty,
                    uncertainty,
                });
            }
        }
        best.ok_or_else(|| GpuError::failed("сверка часов видеокарты", "ни одной попытки"))
    }
}

/// Последняя сверка часов и часы, которыми видеокарта подписывается в общем журнале.
#[derive(Default)]
pub(crate) struct CardClock {
    agreement: Mutex<Agreement>,
    journal: Mutex<Option<JournalClock>>,
}

#[derive(Clone, Copy, Default)]
enum Agreement {
    #[default]
    NotAsked,
    Known(ClockMatch),
    /// Драйвер обещал сводить часы и не смог: больше не спрашиваем.
    Refused,
}

impl CardClock {
    /// Свежая сверка. `None`: связь часов неизвестна.
    pub(crate) fn matched(&self, device: &Device) -> Option<ClockMatch> {
        let calibrator = device.calibrator.as_ref()?;
        let mut agreement = self
            .agreement
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match *agreement {
            Agreement::Refused => return None,
            Agreement::Known(known) if known.at.elapsed() < FRESH => return Some(known),
            Agreement::Known(_) | Agreement::NotAsked => {}
        }
        match calibrator.compare() {
            Ok(fresh) => {
                *agreement = Agreement::Known(fresh);
                Some(fresh)
            }
            Err(error) => {
                eprintln!("Часы видеокарты больше не сводятся с часами процессора: {error}");
                *agreement = Agreement::Refused;
                None
            }
        }
    }

    /// Чем подписывать проходы в общем журнале. Заодно отдаёт ему сверку, если та свежее прежней. `matched` — `None`,
    /// когда связь часов неизвестна: тогда отсчёт идёт от такта `tick`, и журнал знает только длины. `None` в ответе —
    /// журнала нет.
    pub(crate) fn for_journal(
        &self,
        scale: TickScale,
        matched: Option<ClockMatch>,
        tick: u64,
    ) -> Option<CardTime> {
        let recorder = trace::installed()?;
        let mut journal = self.journal.lock().unwrap_or_else(PoisonError::into_inner);
        let sight = matched.map_or(Sight::TickOnly(tick), Sight::Matched);
        JournalClock::follow(&mut journal, recorder, scale, sight)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_survive_the_wrap_of_a_short_counter() {
        let scale = TickScale::new(10.0, 36).unwrap();
        let last = (1u64 << 36) - 1;
        assert_eq!(scale.distance(last, 4), 5);
        assert_eq!(scale.distance(4, last), -5);
        assert_eq!(scale.duration(5), Duration::from_nanos(50));
        // Биты выше настоящих в расчёт не идут, что бы в них ни лежало.
        assert_eq!(scale.distance(1 << 40, (1 << 41) + 7), 7);
        let whole = TickScale::new(1.0, 64).unwrap();
        assert_eq!(whole.distance(u64::MAX, 1), 2);
        assert_eq!(scale.common(whole), scale);
    }

    #[test]
    fn a_queue_without_time_marks_is_named_so() {
        assert_eq!(TickScale::new(1.0, 0), None);
    }

    #[test]
    fn a_far_moment_is_less_certain_than_a_near_one() {
        let scale = TickScale::new(1.0, 64).unwrap();
        let known = ClockMatch {
            tick: 5_000_000_000,
            at: Instant::now(),
            uncertainty: Duration::from_micros(1),
        };
        let near = known.moment(scale, known.tick).unwrap();
        assert_eq!((near.at, near.uncertainty), (known.at, known.uncertainty));
        let before = known.moment(scale, known.tick - 1_000_000_000).unwrap();
        assert_eq!(known.at - before.at, Duration::from_secs(1));
        assert_eq!(before.uncertainty, Duration::from_micros(101));
    }
}
