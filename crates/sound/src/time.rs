//! Точный пересчёт времени: проект, аудиокадры, кадры видео и доли такта.
//!
//! Правило одно на все сетки. Номер места, которое идёт сейчас, округляется вниз, а начало места — вверх.
//! Тогда начало любого места принадлежит ему самому, и дорога «номер → время → номер» ничего не теряет.
//! Каждый перевод считается от нуля сетки, а не от прошлого ответа, поэтому ошибка не копится.
use std::num::NonZeroU32;

/// Тиков в секунде: шаг времени документа и движка. Не настройка: в этих тиках записаны проекты.
pub const TICKS_PER_SECOND: i64 = 35_280_000;

/// Момент проекта в тиках.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectTime(i64);

essence::essence! { struct ProjectTime(own) }

impl ProjectTime {
    pub const ZERO: Self = Self(0);

    pub const fn from_ticks(ticks: i64) -> Self {
        Self(ticks)
    }

    pub const fn ticks(self) -> i64 {
        self.0
    }
}

/// Равномерная сетка от нуля проекта: место номер `n` начинается через `n · ticks / places` тиков.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lattice {
    pub(crate) ticks: i128,
    pub(crate) places: i128,
}

impl Lattice {
    /// Место, которое идёт в этот тик.
    pub(crate) const fn place_at(self, ticks: i128) -> i64 {
        to_i64((ticks * self.places).div_euclid(self.ticks))
    }

    /// Первый тик места.
    pub(crate) const fn start_of(self, place: i64) -> i64 {
        to_i64(divide_up(place as i128 * self.ticks, self.places))
    }
}

/// Деление с округлением вверх при любом знаке делимого; делитель больше нуля.
pub(crate) const fn divide_up(dividend: i128, divisor: i128) -> i128 {
    -(-dividend).div_euclid(divisor)
}

/// Край берётся вместо переполнения: моментов дальше девяти тысяч лет в проекте не бывает.
pub(crate) const fn to_i64(value: i128) -> i64 {
    if value > i64::MAX as i128 {
        i64::MAX
    } else if value < i64::MIN as i128 {
        i64::MIN
    } else {
        value as i64
    }
}

/// Частота звука в герцах.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SampleRate(NonZeroU32);

impl SampleRate {
    /// `None` — нулевой частоты не бывает.
    pub const fn new(hertz: u32) -> Option<Self> {
        match NonZeroU32::new(hertz) {
            Some(hertz) => Some(Self(hertz)),
            None => None,
        }
    }

    pub const fn hertz(self) -> u32 {
        self.0.get()
    }

    const fn lattice(self) -> Lattice {
        Lattice {
            ticks: TICKS_PER_SECOND as i128,
            places: self.0.get() as i128,
        }
    }

    /// Аудиокадр, который звучит в этот момент.
    pub const fn frame_at(self, at: ProjectTime) -> i64 {
        self.lattice().place_at(at.0 as i128)
    }

    /// Первый тик аудиокадра.
    pub const fn start_of(self, frame: i64) -> ProjectTime {
        ProjectTime(self.lattice().start_of(frame))
    }

    /// Сколько аудиокадров нужно, чтобы вместить столько секунд.
    pub fn frames_in(self, seconds: f64) -> u64 {
        (seconds.max(0.0) * f64::from(self.hertz())).ceil() as u64
    }
}

/// Частота кадров видео точной дробью: 24000/1001 не превращается в 23,976.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VideoRate {
    numerator: NonZeroU32,
    denominator: NonZeroU32,
}

impl VideoRate {
    /// `None` — ни частоты, ни знаменателя, равных нулю, не бывает.
    pub const fn new(numerator: u32, denominator: u32) -> Option<Self> {
        match (NonZeroU32::new(numerator), NonZeroU32::new(denominator)) {
            (Some(numerator), Some(denominator)) => Some(Self {
                numerator,
                denominator,
            }),
            _ => None,
        }
    }

    const fn lattice(self) -> Lattice {
        Lattice {
            ticks: TICKS_PER_SECOND as i128 * self.denominator.get() as i128,
            places: self.numerator.get() as i128,
        }
    }

    /// Кадр видео, который виден в этот момент.
    pub const fn picture_at(self, at: ProjectTime) -> i64 {
        self.lattice().place_at(at.0 as i128)
    }

    /// Первый тик кадра видео.
    pub const fn start_of(self, picture: i64) -> ProjectTime {
        ProjectTime(self.lattice().start_of(picture))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [u32; 9] = [
        8_000, 32_000, 37_123, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
    ];

    #[test]
    fn a_frame_survives_the_way_through_project_time() {
        for hertz in RATES {
            let rate = SampleRate::new(hertz).unwrap();
            let far = i64::from(hertz) * 86_400;
            for first in [-1000, 0, far] {
                for frame in first..first + 1000 {
                    let start = rate.start_of(frame);
                    assert_eq!(rate.frame_at(start), frame, "{hertz} Гц");
                    let before = ProjectTime::from_ticks(start.ticks() - 1);
                    assert_eq!(rate.frame_at(before), frame - 1, "{hertz} Гц");
                }
            }
        }
    }

    /// Кадр видео → время → аудиокадр. Длина одного кадра в аудиокадрах дробная, и если складывать
    /// округлённую, за сутки набежали бы минуты. Здесь ошибки нет и на последнем кадре суток.
    #[test]
    fn a_day_of_pictures_never_drifts_from_the_sound() {
        for (numerator, denominator) in [(24_000, 1001), (30_000, 1001), (60, 1)] {
            let video = VideoRate::new(numerator, denominator).unwrap();
            let sound = SampleRate::new(48_000).unwrap();
            let day = 86_400 * i64::from(numerator) / i64::from(denominator);
            for picture in [0, 1, 1001, day / 3, day] {
                let start = video.start_of(picture);
                assert_eq!(video.picture_at(start), picture);
                let exact = i128::from(picture) * i128::from(denominator) * 48_000;
                let exact = to_i64(exact.div_euclid(i128::from(numerator)));
                let heard = sound.frame_at(start);
                assert!((heard - exact).abs() <= 1, "{picture}: {heard} и {exact}");
            }
        }
    }
}
