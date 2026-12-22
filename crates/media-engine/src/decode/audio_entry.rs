//! С какого места читать файл, чтобы после прыжка звук совпал со сплошным чтением.
//!
//! Отсчёты файла в 44,1 кГц и монтажа в 48 кГц совпадают лишь 300 раз в секунду. Перевод
//! частоты, начатый с любого другого места, сдвигает звук на долю отсчёта. Ухо сдвига не
//! заметит, но смесь с тем же звуком без сдвига потеряет верхние частоты.
use super::audio_source::SoundSource;
use crate::time::{MediaTime, TICKS_PER_SECOND};

/// Переводу частоты нужны соседние отсчёты: первые он считает по неполным данным.
const RESAMPLER_LEAD: MediaTime = MediaTime::from_ticks(TICKS_PER_SECOND / 100);

/// Где войти в звук и сколько отрезать, чтобы оказаться в нужном месте.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    /// Отсюда читают источник.
    pub(super) from: MediaTime,
    /// Столько отсчётов монтажа лежит между входом и нужным местом.
    pub(super) skip: i64,
}

impl Entry {
    pub(super) const BEGINNING: Self = Self {
        from: MediaTime::ZERO,
        skip: 0,
    };

    /// Вход для момента `at`, когда на выходе нужна частота `output_rate`.
    pub(super) fn before(at: MediaTime, source: &SoundSource, output_rate: u32) -> Self {
        let lead = match source {
            SoundSource::Forward(_) => RESAMPLER_LEAD,
            // Готовый звук меняет силу очистки с первого же отданного отсчёта. Отрезанный
            // разгон съел бы плавный переход, и осталась бы ступенька.
            SoundSource::Plain(_) | SoundSource::Backward(_) => MediaTime::ZERO,
        };
        Self::between(at, lead, source.rate(), output_rate)
    }

    fn between(at: MediaTime, lead: MediaTime, source_rate: u32, output_rate: u32) -> Self {
        // Одинаковые частоты совпадают на каждом отсчёте. Ноль — частота ещё не известна.
        if source_rate == output_rate || source_rate == 0 || output_rate == 0 {
            return Self { from: at, skip: 0 };
        }
        let meetings = common_divisor(source_rate, output_rate);
        let earlier = at.saturating_sub(lead).max(MediaTime::ZERO);
        let meeting = earlier.to_samples(meetings);
        let from = MediaTime::from_samples(meeting, meetings);
        let passed = meeting * i64::from(output_rate / meetings);
        Self {
            from,
            skip: (at.to_samples(output_rate) - passed).max(0),
        }
    }
}

/// Сколько раз в секунду совпадают отсчёты двух частот.
const fn common_divisor(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(sample: i64, source_rate: u32, output_rate: u32) -> Entry {
        let at = MediaTime::from_samples(sample, output_rate);
        Entry::between(at, RESAMPLER_LEAD, source_rate, output_rate)
    }

    #[test]
    fn different_rates_enter_where_both_have_a_sample() {
        for sample in [0, 1, 159, 160, 479, 480, 481, 48_000, 1_234_567] {
            let entry = entry(sample, 44_100, 48_000);
            let ticks = entry.from.ticks();
            assert_eq!(ticks % (TICKS_PER_SECOND / 300), 0, "{sample}");
            // Вход и отрезанное вместе дают ровно нужный отсчёт.
            assert_eq!(entry.from.to_samples(48_000) + entry.skip, sample);
            assert!(entry.skip >= sample.min(480), "{sample}: {entry:?}");
        }
    }

    #[test]
    fn same_or_unknown_rate_enters_right_there() {
        for rate in [48_000, 0] {
            let entry = entry(777, rate, 48_000);
            assert_eq!(entry.from, MediaTime::from_samples(777, 48_000));
            assert_eq!(entry.skip, 0);
        }
    }
}
