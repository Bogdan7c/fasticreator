//! Как ввозить рисунки SVG: раздел `[drawings]` файла настроек. Своих полей в окне у него нет: размер
//! правят прямо в кадре, а обновление включено у каждой графики отдельно.
use super::described::described;
use serde::{Deserialize, Serialize};

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    pub struct DrawingSettings {
        /// Какую часть кадра занимает новый рисунок, в процентах. Лист той же формы, что и кадр, занимает
        /// его целиком.
        #[setting(choice().within(Self::SIZES))]
        pub size_percent: f32,
        /// Обновлять ли новый рисунок, когда его файл меняется.
        #[setting(choice())]
        pub follows_file: bool,
    }
}

impl Default for DrawingSettings {
    fn default() -> Self {
        Self {
            size_percent: 60.0,
            follows_file: true,
        }
    }
}

impl DrawingSettings {
    /// Мельче рисунок в кадре не найти, а крупнее он вылез бы за край вдесятеро.
    const SIZES: std::ops::RangeInclusive<f32> = 1.0..=1000.0;

    /// Доля кадра. Нелепое число из файла прижато.
    pub fn share(&self) -> f32 {
        let percent = if self.size_percent.is_finite() {
            self.size_percent
        } else {
            Self::default().size_percent
        };
        percent.clamp(*Self::SIZES.start(), *Self::SIZES.end()) / 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_sizes_are_clamped() {
        for (percent, share) in [(60.0, 0.6), (-5.0, 0.01), (1e9, 10.0), (f32::NAN, 0.6)] {
            let settings = DrawingSettings {
                size_percent: percent,
                ..DrawingSettings::default()
            };
            assert!((settings.share() - share).abs() < 1e-6, "{percent}");
        }
    }
}
