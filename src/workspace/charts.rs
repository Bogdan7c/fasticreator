//! Какой появляется новая диаграмма: раздел `[charts]` файла настроек. Своих полей в окне у него нет: у
//! готовой диаграммы всё это меняют в инспекторе.
use crate::model::{
    chart::{ChartInk, Growth},
    repaint::Shade,
    time::{TICKS_PER_SECOND, Time},
};
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};

described! {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct ChartSettings {
        /// Цвета по порядку, как `#ff7a3d`. У полос первый цвет — у первой полосы, второй — у остальных; куски
        /// кольца берут цвета подряд.
        #[setting(choice())]
        pub colors: Vec<String>,
        /// Черта, от которой растут полосы.
        #[setting(choice())]
        pub axis_color: String,
        /// Сколько секунд длится новая диаграмма.
        #[setting(choice().within(Self::LENGTHS))]
        pub seconds: f32,
        /// Сколько секунд растёт одна деталь. Ноль — диаграмма появляется готовой.
        #[setting(choice().within(0.0..=Self::MOST_SECONDS))]
        pub grow_seconds: f32,
        /// Через сколько секунд начинает расти следующая.
        #[setting(choice().within(0.0..=Self::MOST_SECONDS))]
        pub grow_step_seconds: f32,
    }
}

impl Default for ChartSettings {
    fn default() -> Self {
        let colors = [
            "#ff7a3d", "#d8d9de", "#8d93a5", "#5b8def", "#46b39d", "#e2b04a",
        ];
        Self {
            colors: colors.map(str::to_owned).to_vec(),
            axis_color: "#6b6d7a".to_owned(),
            seconds: 5.0,
            grow_seconds: 0.8,
            grow_step_seconds: 0.1,
        }
    }
}

impl ChartSettings {
    /// Дольше минуты одна деталь не растёт.
    const MOST_SECONDS: f32 = 60.0;
    const LENGTHS: std::ops::RangeInclusive<f32> = 0.1..=3600.0;

    /// Цвета новой диаграммы. Строка, которая не цвет, пропускается; не осталось ни одной — берутся обычные.
    pub fn ink(&self) -> ChartInk {
        let usual = Self::default();
        let read = |colors: &[String]| -> Vec<Shade> {
            let colors = colors.iter();
            colors.filter_map(|text| Shade::from_label(text)).collect()
        };
        let mut series = read(&self.colors);
        if series.is_empty() {
            series = read(&usual.colors);
        }
        let axis = Shade::from_label(&self.axis_color);
        ChartInk {
            axis: axis
                .or_else(|| Shade::from_label(&usual.axis_color))
                .unwrap_or_default(),
            series,
        }
    }

    /// Длина новой диаграммы. Нелепое число из файла прижато.
    pub fn length(&self) -> Time {
        let seconds = if self.seconds.is_finite() {
            self.seconds
        } else {
            Self::default().seconds
        };
        let seconds = seconds.clamp(*Self::LENGTHS.start(), *Self::LENGTHS.end());
        Time::from_ticks((f64::from(seconds) * TICKS_PER_SECOND as f64) as i64)
    }

    /// `None` — диаграмма появляется готовой.
    pub fn growth(&self) -> Option<Growth> {
        let usual = Self::default();
        let time = |seconds: f32, usual: f32| {
            let seconds = if seconds.is_finite() { seconds } else { usual };
            let seconds = seconds.clamp(0.0, Self::MOST_SECONDS);
            Time::from_ticks((f64::from(seconds) * TICKS_PER_SECOND as f64) as i64)
        };
        let length = time(self.grow_seconds, usual.grow_seconds);
        (length > Time::ZERO).then(|| Growth {
            length,
            step: time(self.grow_step_seconds, usual.grow_step_seconds),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typo_in_the_file_does_not_spoil_the_colors() {
        let settings = ChartSettings {
            colors: vec!["#00ff00".to_owned(), "green".to_owned()],
            axis_color: "#12".to_owned(),
            ..ChartSettings::default()
        };
        assert_eq!(settings.ink().series, [Shade([0, 255, 0])]);
        assert_eq!(settings.ink().axis, ChartSettings::default().ink().axis);
        let empty = ChartSettings {
            colors: Vec::new(),
            ..ChartSettings::default()
        };
        assert_eq!(empty.ink(), ChartSettings::default().ink());
    }

    #[test]
    fn growth_can_be_switched_off_and_is_kept_within_a_minute() {
        let growth = |grow_seconds| {
            let settings = ChartSettings {
                grow_seconds,
                ..ChartSettings::default()
            };
            settings.growth().map(|growth| growth.length.as_secs_f64())
        };
        assert_eq!(growth(0.0), None);
        assert_eq!(growth(-4.0), None);
        assert_eq!(growth(1e9), Some(60.0));
        assert!((growth(f32::NAN).unwrap() - 0.8).abs() < 1e-3);
    }
}
