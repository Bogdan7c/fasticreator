//! Готовые форматы кадра и зоны площадок: раздел `[frame_formats]` файла настроек.
//!
//! Своего окна у списков нет: зону правят прямо в просмотре, а сами списки — в файле.
use super::described::described;
use crate::model::{
    project::SafeZone,
    settings::FrameSize,
    time::{TICKS_PER_SECOND, Time},
};
use serde::{Deserialize, Serialize};

/// Как предмет превращается в ключи места.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeepCare {
    pub smoothing: Time,
    /// Насколько ключам можно отойти от пути: доля высоты кадра.
    pub looseness: f32,
}

/// Место у краёв, которое закрывает площадка, в процентах кадра.
///
/// Официальных чисел для обычных роликов площадки не дают, есть только для рекламы. Поэтому это заготовки, а
/// не правило.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZonePreset {
    pub name: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl ZonePreset {
    fn new(name: &str, [left, top, right, bottom]: [f32; 4]) -> Self {
        Self {
            name: name.to_owned(),
            left,
            top,
            right,
            bottom,
        }
    }

    /// `None` — зона из файла не оставляет свободного места.
    fn zone(&self) -> Option<SafeZone> {
        let zone = SafeZone {
            name: self.name.clone(),
            left: self.left / 100.0,
            top: self.top / 100.0,
            right: self.right / 100.0,
            bottom: self.bottom / 100.0,
        };
        Some(zone).filter(SafeZone::is_sound)
    }
}

described! {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct FrameFormatSettings {
        /// Пропорции, которые предлагает кнопка нового формата: ширина и высота.
        #[setting(choice())]
        shapes: Vec<[u32; 2]>,
        /// Места у краёв кадра, которые закрывают площадки, в процентах.
        #[setting(choice())]
        zones: Vec<ZonePreset>,
        /// Насколько плавно кадр едет за предметом: миллисекунды в обе стороны.
        #[setting(choice().within(0..=Self::MOST_SMOOTHING_MS))]
        keep_smoothing_ms: u32,
        /// Насколько ключам можно отойти от пути предмета, проценты высоты кадра. Больше — ключей меньше.
        #[setting(choice().within(0.0..=Self::MOST_LOOSENESS))]
        keep_looseness: f32,
    }
}

impl FrameFormatSettings {
    /// Дольше кадр отставал бы от предмета на глаз.
    const MOST_SMOOTHING_MS: u32 = 5_000;
    /// Дальше предмет выходил бы из кадра.
    const MOST_LOOSENESS: f32 = 20.0;

    /// Нелепые числа из файла прижаты к пределам.
    pub fn keep_care(&self) -> KeepCare {
        let smoothing = self.keep_smoothing_ms.min(Self::MOST_SMOOTHING_MS);
        let looseness = if self.keep_looseness.is_finite() {
            self.keep_looseness.clamp(0.0, Self::MOST_LOOSENESS)
        } else {
            Self::default().keep_looseness
        };
        KeepCare {
            smoothing: Time::from_ticks(i64::from(smoothing) * TICKS_PER_SECOND / 1000),
            looseness: looseness / 100.0,
        }
    }

    /// Готовые форматы к основному кадру `main`: короткая сторона у них такая же, поэтому буквы остаются
    /// того же размера. Стороны чётные: иначе такой кадр не вывести в файл.
    pub fn sizes(&self, main: FrameSize) -> Vec<FrameSize> {
        let short = main.width().min(main.height());
        let shapes = self.shapes.iter();
        shapes
            .filter(|sides| sides.iter().all(|side| *side > 0))
            .filter_map(|[width, height]| {
                let least = f64::from(*width.min(height));
                let side = |part: u32| {
                    let half = (f64::from(part) * f64::from(short) / least / 2.0).round();
                    (half as u32).saturating_mul(2)
                };
                FrameSize::new(side(*width), side(*height)).ok()
            })
            .collect()
    }

    pub fn zones(&self) -> Vec<SafeZone> {
        self.zones.iter().filter_map(ZonePreset::zone).collect()
    }
}

impl Default for FrameFormatSettings {
    fn default() -> Self {
        Self {
            shapes: vec![[9, 16], [1, 1], [4, 5], [16, 9], [4, 3]],
            // Числа для рекламы на июль–декабрь 2026 года, пересчитанные с кадра 1080×1920.
            zones: vec![
                ZonePreset::new("TikTok", [11.1, 12.5, 11.1, 34.4]),
                ZonePreset::new("Reels", [6.0, 14.0, 6.0, 35.0]),
                ZonePreset::new("Shorts", [4.4, 15.0, 17.8, 35.0]),
                ZonePreset::new("Title safe", [5.0; 4]),
            ],
            keep_smoothing_ms: 400,
            keep_looseness: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_the_short_side_of_the_main_frame() {
        let main = FrameSize::new(3840, 2160).unwrap();
        let sizes = FrameFormatSettings::default().sizes(main);
        let sizes: Vec<_> = sizes.iter().map(|size| size.label()).collect();
        assert_eq!(sizes[..3], ["2160×3840", "2160×2160", "2160×2700"]);
    }

    #[test]
    fn a_broken_list_from_the_file_is_not_offered() {
        let settings: FrameFormatSettings = toml::from_str(
            r#"
            shapes = [[0, 5], [2, 1]]
            [[zones]]
            name = "Everything"
            left = 60.0
            top = 0.0
            right = 60.0
            bottom = 0.0
            "#,
        )
        .unwrap();
        let main = FrameSize::new(1920, 1080).unwrap();
        assert_eq!(settings.sizes(main).len(), 1);
        assert!(settings.zones().is_empty());
        let silly = FrameFormatSettings {
            keep_looseness: f32::NAN,
            keep_smoothing_ms: u32::MAX,
            ..settings
        };
        assert_eq!(silly.keep_care().looseness, 0.01);
        assert_eq!(silly.keep_care().smoothing.as_secs_f64(), 5.0);
    }
}
