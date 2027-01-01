//! Точное время движка: целые тики без накопления ошибки округления.
use ffmpeg_next::Rational;
use std::ops::Range;

/// Тиков в секунде. Делится без остатка на частоты кадров и на 44,1 и 48 кГц; на 32, 96 и 192 кГц
/// отсчёт занимает дробное число тиков, см. [`MediaTime::from_samples`].
/// Совпадает с шагом времени документа Fasticreator.
pub const TICKS_PER_SECOND: i64 = 35_280_000;

/// Момент или длительность в тиках.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaTime(i64);

essence::essence! { struct MediaTime(ticks) }

impl MediaTime {
    pub const ZERO: Self = Self(0);
    pub const MAX: Self = Self(i64::MAX);

    pub const fn from_ticks(ticks: i64) -> Self {
        Self(ticks)
    }

    pub const fn ticks(self) -> i64 {
        self.0
    }

    pub fn from_secs_f64(seconds: f64) -> Self {
        Self((seconds * TICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / TICKS_PER_SECOND as f64
    }

    pub const fn saturating_add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    pub const fn saturating_sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }

    /// Переводит тики в шкалу потока, округляя вниз: кадр показывается с момента своего PTS.
    pub(crate) fn to_stream_units(self, time_base: Rational) -> i64 {
        let numerator = i128::from(self.0) * i128::from(time_base.denominator());
        let denominator = i128::from(TICKS_PER_SECOND) * i128::from(time_base.numerator().max(1));
        clamp_to_i64(numerator.div_euclid(denominator))
    }

    pub(crate) fn from_stream_units(units: i64, time_base: Rational) -> Self {
        let numerator =
            i128::from(units) * i128::from(time_base.numerator()) * i128::from(TICKS_PER_SECOND);
        Self(clamp_to_i64(
            numerator.div_euclid(i128::from(time_base.denominator().max(1))),
        ))
    }

    /// Номер звукового отсчёта, который звучит в этот момент.
    pub fn to_samples(self, sample_rate: u32) -> i64 {
        clamp_to_i64(
            (i128::from(self.0) * i128::from(sample_rate)).div_euclid(i128::from(TICKS_PER_SECOND)),
        )
    }

    /// Первый тик, в который звучит этот отсчёт. Округление вверх: тик раньше принадлежал бы ещё
    /// прошлому отсчёту, и [`Self::to_samples`] вернул бы его.
    pub fn from_samples(samples: i64, sample_rate: u32) -> Self {
        let ticks = i128::from(samples) * i128::from(TICKS_PER_SECOND);
        Self(clamp_to_i64(divide_up(
            ticks,
            i128::from(sample_rate.max(1)),
        )))
    }
}

/// Номер звукового отсчёта, который звучит в метке потока. Мимо тиков: метка бывает точнее тика,
/// и по дороге через него отсчёт терялся бы.
pub(crate) fn stream_units_to_samples(units: i64, time_base: Rational, sample_rate: u32) -> i64 {
    let numerator = i128::from(units) * i128::from(time_base.numerator()) * i128::from(sample_rate);
    clamp_to_i64(numerator.div_euclid(i128::from(time_base.denominator().max(1))))
}

/// Деление с округлением вверх при любом знаке делимого; делитель больше нуля.
const fn divide_up(dividend: i128, divisor: i128) -> i128 {
    -(-dividend).div_euclid(divisor)
}

fn clamp_to_i64(value: i128) -> i64 {
    value.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Полуоткрытый интервал: конец в него не входит, поэтому соседние клипы не накладываются.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaRange {
    pub start: MediaTime,
    pub end: MediaTime,
}

impl MediaRange {
    pub const fn new(start: MediaTime, end: MediaTime) -> Self {
        Self { start, end }
    }

    pub fn contains(self, at: MediaTime) -> bool {
        self.start <= at && at < self.end
    }

    pub const fn duration(self) -> MediaTime {
        self.end.saturating_sub(self.start)
    }

    pub fn intersects(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Общая часть. `None` — её нет.
    pub fn common_with(self, other: Self) -> Option<Self> {
        let common = Self::new(self.start.max(other.start), self.end.min(other.end));
        (common.start < common.end).then_some(common)
    }

    /// Самый короткий отрезок, в котором помещаются оба.
    #[must_use]
    pub fn joined_with(self, other: Self) -> Self {
        Self::new(self.start.min(other.start), self.end.max(other.end))
    }
}

/// Частота кадров точной дробью: 30000/1001 не превращается в 29.97.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRate {
    pub numerator: u32,
    pub denominator: u32,
}

impl FrameRate {
    pub fn frame_start(self, index: i64) -> MediaTime {
        // Округление вверх гарантирует, что начало кадра попадает именно в этот кадр.
        let numerator =
            i128::from(index) * i128::from(self.denominator) * i128::from(TICKS_PER_SECOND);
        MediaTime(clamp_to_i64(divide_up(
            numerator,
            i128::from(self.numerator.max(1)),
        )))
    }

    /// Номер кадра, который виден в этот момент.
    pub fn frame_index(self, at: MediaTime) -> i64 {
        let denominator = i128::from(self.denominator.max(1)) * i128::from(TICKS_PER_SECOND);
        clamp_to_i64((i128::from(at.0) * i128::from(self.numerator)).div_euclid(denominator))
    }

    /// Номер первого кадра, который начинается не раньше `at`.
    fn first_from(self, at: MediaTime) -> i64 {
        let shown = self.frame_index(at);
        if self.frame_start(shown) < at {
            shown + 1
        } else {
            shown
        }
    }
}

/// Кадры, которые рисуют подряд, и моменты, в которые это делают. И тот, кто рисует, и тот, кто заранее судит, всего ли рисованию хватит,
/// берут моменты отсюда: свои они посчитали бы по-разному.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frames {
    /// Где стоит нулевой кадр.
    origin: MediaTime,
    rate: FrameRate,
    first: i64,
    end: i64,
}

impl Frames {
    /// Кадры ролика: первый стоит ровно в начале записанного отрезка, где бы оно ни было. Последний неполный тоже виден.
    pub fn of_film(range: MediaRange, rate: FrameRate) -> Self {
        Self {
            origin: range.start,
            rate,
            first: 0,
            end: rate.first_from(range.duration()),
        }
    }

    /// Кадры окна, которые начинаются в отрезке `range`: они отсчитаны от начала монтажа.
    pub fn of_montage(range: MediaRange, rate: FrameRate) -> Self {
        let [first, end] = [range.start, range.end].map(|at| rate.first_from(at));
        Self {
            origin: MediaTime::ZERO,
            rate,
            first,
            end,
        }
    }

    /// Кадр окна, который виден в момент `at`.
    pub fn around(at: MediaTime, rate: FrameRate) -> Self {
        let shown = rate.frame_index(at);
        Self {
            origin: MediaTime::ZERO,
            rate,
            first: shown,
            end: shown + 1,
        }
    }

    /// Один кадр, который рисуют ровно в `at`.
    pub(crate) const fn exactly(at: MediaTime, rate: FrameRate) -> Self {
        Self {
            origin: at,
            rate,
            first: 0,
            end: 1,
        }
    }

    pub fn count(&self) -> i64 {
        (self.end - self.first).max(0)
    }

    pub(crate) const fn numbers(&self) -> Range<i64> {
        self.first..self.end
    }

    pub(crate) fn moment(&self, number: i64) -> MediaTime {
        self.origin.saturating_add(self.rate.frame_start(number))
    }

    pub fn moments(self) -> impl Iterator<Item = MediaTime> {
        self.numbers().map(move |number| self.moment(number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_index_round_trips_for_fractional_rates() {
        for rate in [(30_000, 1001), (24_000, 1001), (25, 1), (60, 1)] {
            let rate = FrameRate {
                numerator: rate.0,
                denominator: rate.1,
            };
            for index in [0, 1, 2, 999, 107_892] {
                assert_eq!(rate.frame_index(rate.frame_start(index)), index);
                let before = MediaTime(rate.frame_start(index).0 - 1);
                assert_eq!(rate.frame_index(before), index - 1);
            }
        }
    }

    #[test]
    fn stream_units_and_samples_keep_exact_seconds() {
        let base = Rational::new(1, 90_000);
        let two_seconds = MediaTime::from_secs_f64(2.0);
        assert_eq!(two_seconds.to_stream_units(base), 180_000);
        assert_eq!(MediaTime::from_stream_units(180_000, base), two_seconds);
        assert_eq!(two_seconds.to_samples(48_000), 96_000);
        assert_eq!(MediaTime::from_samples(96_000, 48_000), two_seconds);
    }

    /// Прыжок на отсчёт идёт через тики: по дороге отсчёт не вправе потеряться ни на какой частоте.
    #[test]
    fn every_sample_survives_the_way_through_ticks() {
        for rate in [
            8_000, 11_025, 16_000, 22_050, 32_000, 37_123, 44_100, 48_000, 88_200, 96_000, 176_400,
            192_000, 768_000,
        ] {
            let far = i64::from(rate) * 86_400;
            for start in [-1000, 0, 48_000, far] {
                for sample in start..start + 1000 {
                    let at = MediaTime::from_samples(sample, rate);
                    assert_eq!(at.to_samples(rate), sample, "{rate} Гц");
                    let before = MediaTime(at.0 - 1);
                    assert_eq!(before.to_samples(rate), sample - 1, "{rate} Гц");
                }
            }
        }
    }

    /// Там, где отсчёт занимает целое число тиков, перевод точен: округлять нечего.
    #[test]
    fn usual_rates_hold_a_whole_number_of_ticks() {
        for (rate, ticks) in [(44_100, 800), (48_000, 735), (88_200, 400), (176_400, 200)] {
            for sample in [-7, 0, 1, 2, 3, 12_345_677] {
                assert_eq!(MediaTime::from_samples(sample, rate).0, sample * ticks);
            }
        }
    }

    /// Метка потока, у которого единица времени и есть отсчёт, находит свой отсчёт всегда. А на
    /// ходовых частотах прямой путь отвечает то же, что и путь через тики.
    #[test]
    fn stream_marks_find_their_sample_directly() {
        for rate in [32_000, 44_100, 48_000, 96_000, 192_000] {
            let own = Rational::new(1, rate as i32);
            for units in [-1025, 0, 1, 3, 4097, 1_234_567] {
                assert_eq!(stream_units_to_samples(units, own, rate), units, "{rate}");
            }
        }
        for rate in [44_100, 48_000] {
            for scale in [1000, 90_000, 44_100, 48_000, 14_112_000] {
                let base = Rational::new(1, scale);
                for units in (-3000..3000).chain(77_777_000..77_780_000) {
                    let through_ticks = MediaTime::from_stream_units(units, base).to_samples(rate);
                    let direct = stream_units_to_samples(units, base, rate);
                    assert_eq!(direct, through_ticks, "{units} по 1/{scale} на {rate} Гц");
                }
            }
        }
    }

    #[test]
    fn neighbouring_ranges_do_not_overlap() {
        let left = MediaRange::new(MediaTime(0), MediaTime(10));
        let right = MediaRange::new(MediaTime(10), MediaTime(20));
        assert!(!left.contains(MediaTime(10)));
        assert!(right.contains(MediaTime(10)));
        assert!(!left.intersects(right));
    }
}
