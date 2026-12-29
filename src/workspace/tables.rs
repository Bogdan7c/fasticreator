//! Как ввозить таблицы: раздел `[tables]` файла настроек. Своих полей в окне у него нет: обновление
//! включают у каждой таблицы отдельно.
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct TableSettings {
        /// Обновлять ли новую таблицу, когда её файл меняется.
        #[setting(choice())]
        pub follows_file: bool,
        /// Сколько секунд бежит число нового счётчика, если длина движений не задана в настройках.
        #[setting(choice().within(Self::COUNT_LENGTHS))]
        pub count_seconds: f32,
        /// Больше клипов или видео из одной таблицы за раз не делать: случайная выгрузка на тысячи строк забила бы
        /// монтаж.
        #[setting(choice().within(Self::COPIES))]
        pub most_copies: usize,
    }
}

impl Default for TableSettings {
    fn default() -> Self {
        Self {
            follows_file: true,
            count_seconds: 1.5,
            most_copies: 500,
        }
    }
}

impl TableSettings {
    /// Быстрее числа не разглядеть, а дольше минуты за ними не следят.
    const COUNT_LENGTHS: std::ops::RangeInclusive<f32> = 0.1..=60.0;
    /// Тысячи клипов редактор ещё тянет, а десятки тысяч уже нет.
    const COPIES: std::ops::RangeInclusive<usize> = 1..=5_000;

    /// Нелепое число из файла прижато.
    pub fn count_length(&self) -> Time {
        let seconds = if self.count_seconds.is_finite() {
            self.count_seconds
        } else {
            Self::default().count_seconds
        };
        let seconds = seconds.clamp(*Self::COUNT_LENGTHS.start(), *Self::COUNT_LENGTHS.end());
        Time::from_ticks((f64::from(seconds) * TICKS_PER_SECOND as f64) as i64)
    }

    /// Нелепое число из файла прижато.
    pub fn copies_limit(&self) -> usize {
        self.most_copies
            .clamp(*Self::COPIES.start(), *Self::COPIES.end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silly_number_of_copies_is_clamped() {
        for (copies, limit) in [(0, 1), (20, 20), (usize::MAX, 5_000)] {
            let settings = TableSettings {
                most_copies: copies,
                ..TableSettings::default()
            };
            assert_eq!(settings.copies_limit(), limit);
        }
    }

    #[test]
    fn a_silly_length_is_clamped() {
        for (seconds, length) in [(1.5, 1.5), (-3.0, 0.1), (1e9, 60.0), (f32::NAN, 1.5)] {
            let settings = TableSettings {
                count_seconds: seconds,
                ..TableSettings::default()
            };
            let shown = settings.count_length().as_secs_f64();
            assert!((shown - length).abs() < 1e-3, "{seconds}: {shown}");
        }
    }
}
