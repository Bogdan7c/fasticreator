//! Диапазон цвета числами приборов. Им маска выбирает место, а штриховка показывает выделенное.
pub use color::signal::{chroma_of, hue_and_saturation, hue_degrees, saturation};

use color::signal::red_direction;

/// Шейдерная часть: структура `ColorRange` и функция `share_in_range`. Ждёт постоянную `LUMA`.
pub(crate) const WGSL: &str = include_str!("render/shaders/color_range.wgsl");

/// Самая большая мягкость: столько захватывается за краем дуги и за краем остальных отрезков.
const SOFTEST_HUE_TURNS: f32 = 0.25;
const SOFTEST_LEVEL: f32 = 0.5;
/// Совсем резкий край рябил бы на шуме, а шейдеру нужен отрезок ненулевой длины.
const SHARPEST: f32 = 0.002;
/// Верхний предел «без предела»: сигнал столько не набирает.
const UNLIMITED: f32 = 1000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorRange {
    /// Середина дуги оттенков: 0 — красный, дальше к жёлтому и зелёному.
    pub hue_degrees: f32,
    /// Ширина дуги; полный круг пропускает и серое.
    pub hue_width: f32,
    /// От и до; 1.0 — окружность векторскопа. Верхняя 1.0 означает «и сильнее».
    pub saturation: [f32; 2],
    /// От и до, как на волне.
    pub brightness: [f32; 2],
    /// 0.0 — резкий край, 1.0 — самый мягкий. Мягкая полоса лежит снаружи отрезков.
    pub softness: f32,
}

impl ColorRange {
    /// Любой цвет.
    pub const ANY: Self = Self {
        hue_degrees: 0.0,
        hue_width: 360.0,
        saturation: [0.0, 1.0],
        brightness: [0.0, 1.0],
        softness: 0.0,
    };

    /// Числа структуры `ColorRange` из шейдера.
    pub(crate) fn numbers(&self) -> [[f32; 4]; 2] {
        let softness = self.softness.clamp(0.0, 1.0);
        let limits = |[one, other]: [f32; 2]| {
            let high = one.max(other);
            [one.min(other), if high >= 1.0 { UNLIMITED } else { high }]
        };
        let [weakest, strongest] = limits(self.saturation);
        let [darkest, brightest] = limits(self.brightness);
        [
            [
                (self.hue_degrees + red_direction()) / 360.0,
                (self.hue_width / 720.0).clamp(0.0, 0.5),
                (softness * SOFTEST_HUE_TURNS).max(SHARPEST),
                (softness * SOFTEST_LEVEL).max(SHARPEST),
            ],
            [weakest, strongest, darkest, brightest],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_ends_and_the_top_of_the_scale_are_understood() {
        let range = ColorRange {
            brightness: [0.8, 0.2],
            ..ColorRange::ANY
        };
        let [hue, limits] = range.numbers();
        assert_eq!(limits, [0.0, UNLIMITED, 0.2, 0.8]);
        assert_eq!(hue[1], 0.5);
    }
}
