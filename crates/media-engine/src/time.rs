//! Точное время движка: целые тики без накопления ошибки округления.
use ffmpeg_next::Rational;

/// Тиков в секунде. Делится без остатка на все ходовые частоты кадров и звука;
/// совпадает с шагом времени документа Fasticut.
pub const TICKS_PER_SECOND: i64 = 35_280_000;

/// Момент или длительность в тиках.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaTime(i64);

impl MediaTime {
    pub const ZERO: Self = Self(0);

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

    pub fn from_samples(samples: i64, sample_rate: u32) -> Self {
        Self(clamp_to_i64(
            i128::from(samples) * i128::from(TICKS_PER_SECOND) / i128::from(sample_rate.max(1)),
        ))
    }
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
        let denominator = i128::from(self.numerator.max(1));
        MediaTime(clamp_to_i64(-((-numerator).div_euclid(denominator))))
    }

    /// Номер кадра, который виден в этот момент.
    pub fn frame_index(self, at: MediaTime) -> i64 {
        let denominator = i128::from(self.denominator.max(1)) * i128::from(TICKS_PER_SECOND);
        clamp_to_i64((i128::from(at.0) * i128::from(self.numerator)).div_euclid(denominator))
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

    #[test]
    fn neighbouring_ranges_do_not_overlap() {
        let left = MediaRange::new(MediaTime(0), MediaTime(10));
        let right = MediaRange::new(MediaTime(10), MediaTime(20));
        assert!(!left.contains(MediaTime(10)));
        assert!(right.contains(MediaTime(10)));
        assert!(!left.intersects(right));
    }
}
