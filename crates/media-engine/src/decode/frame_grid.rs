//! Точное место звукового кадра в файле, где время записано грубо.
//!
//! MKV и WebM хранят время в миллисекундах, а это до 48 отсчётов. Каждый прыжок попадал бы на
//! свою ошибку округления. Но кадры звука идут вплотную и все одной длины, поэтому настоящее
//! место кадра — ближайший узел сетки, отложенной от начала дорожки. У Vorbis кадры разной длины,
//! сетки нет, и остаётся ошибка до миллисекунды.
use ffmpeg_next::Rational;

/// Сетка кадров одной дорожки, в отсчётах файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameGrid {
    /// Где начинается первый кадр дорожки.
    first: i64,
    frame: i64,
    /// На сколько запись времени может ошибиться.
    slack: i64,
}

impl FrameGrid {
    /// `None`: время в файле и так точное или длина кадра неизвестна.
    pub(super) fn new(
        first: i64,
        frame: u32,
        time_base: Rational,
        sample_rate: u32,
    ) -> Option<Self> {
        let ticks_per_second = i64::from(time_base.denominator());
        let samples = i64::from(sample_rate) * i64::from(time_base.numerator());
        if frame == 0 || samples <= 0 || ticks_per_second % samples == 0 {
            return None;
        }
        // Округлены и начало дорожки, и сам кадр; ещё один отсчёт теряет перевод времени.
        let slack = samples / ticks_per_second + 2;
        let frame = i64::from(frame);
        // На короткой сетке соседние узлы не различить.
        (frame > 2 * slack).then_some(Self {
            first,
            frame,
            slack,
        })
    }

    /// Место кадра, который по записи начинается в `start` и длится `length` отсчётов.
    pub(super) fn settle(&self, start: i64, length: i64) -> i64 {
        // У первого кадра декодер срезает разгон, и на узле остаётся только его конец.
        let by_start = self.node(start);
        let by_end = self.node(start + length) - length;
        [by_start, by_end]
            .into_iter()
            .find(|place| (place - start).abs() <= self.slack)
            // Дорожка с разрывом: после него сетка другая, верим записи.
            .unwrap_or(start)
    }

    fn node(&self, at: i64) -> i64 {
        let number = (at - self.first + self.frame / 2).div_euclid(self.frame);
        self.first + number * self.frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn milliseconds() -> FrameGrid {
        FrameGrid::new(-1008, 1024, Rational::new(1, 1000), 48_000).unwrap()
    }

    #[test]
    fn rounded_time_returns_to_the_grid() {
        let grid = milliseconds();
        for number in 0..500 {
            let exact = -1008 + number * 1024;
            let written = (exact as f64 / 48.0).round() as i64 * 48;
            assert_eq!(grid.settle(written, 1024), exact, "{number}");
        }
    }

    #[test]
    fn a_frame_shortened_at_the_start_keeps_its_end_on_the_grid() {
        assert_eq!(milliseconds().settle(-480, 512), -496);
    }

    #[test]
    fn a_gap_in_the_track_is_not_hidden() {
        assert_eq!(milliseconds().settle(100_500, 1024), 100_500);
    }

    #[test]
    fn exact_time_needs_no_grid() {
        for time_base in [Rational::new(1, 48_000), Rational::new(1, 14_112_000)] {
            assert_eq!(FrameGrid::new(0, 1024, time_base, 48_000), None);
        }
        assert_eq!(FrameGrid::new(0, 0, Rational::new(1, 1000), 48_000), None);
    }
}
