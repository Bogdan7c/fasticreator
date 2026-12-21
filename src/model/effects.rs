//! Каталог встроенных эффектов и переходов: названия, ручки, их пределы и единицы.
//!
//! Это единственное место, где описан набор эффектов. Инспектор рисует ползунки по этому
//! описанию, файл проекта хранит значения по ключам отсюда, а движок получает уже
//! проверенные числа. Новый эффект — новая строка каталога и перевод в `engine::effects`.

use std::collections::BTreeMap;

/// На что действует эффект: от этого зависит, какому клипу его можно назначить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectTarget {
    Picture,
    Sound,
}

/// Раздел каталога: по нему эффект попадает на свою вкладку библиотеки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectCategory {
    /// Размытие, ключ, отражение.
    Effect,
    /// Цвет.
    Color,
    /// Звук.
    Sound,
}

/// Единица значения: определяет подпись и знак.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectUnit {
    Percent,
    Pixels,
    Degrees,
    Decibels,
    Hertz,
    /// Степень сжатия «N к одному».
    Ratio,
}

impl EffectUnit {
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Percent => "%",
            Self::Pixels => "px",
            Self::Degrees => "°",
            Self::Decibels => " dB",
            Self::Hertz => " Hz",
            Self::Ratio => ":1",
        }
    }
}

/// Одна ручка эффекта. Ключ попадает в файл проекта и не меняется вместе с подписью.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectParameter {
    pub key: &'static str,
    pub label: &'static str,
    pub min: i32,
    pub max: i32,
    pub default: i32,
    pub unit: EffectUnit,
}

const fn parameter(
    key: &'static str,
    label: &'static str,
    (min, max): (i32, i32),
    default: i32,
    unit: EffectUnit,
) -> EffectParameter {
    EffectParameter {
        key,
        label,
        min,
        max,
        default,
        unit,
    }
}

/// Сила эффекта от нуля до предела.
const FULL: (i32, i32) = (0, 100);
/// Отклонение в обе стороны от «без изменений».
const BOTH_WAYS: (i32, i32) = (-100, 100);
const GAIN: (i32, i32) = (-24, 24);
const FREQUENCY: (i32, i32) = (20, 16_000);

/// Встроенный эффект с числовыми ручками.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltInEffect {
    GaussianBlur,
    Sharpen,
    Denoise,
    ChromaKey,
    Vignette,
    FlipHorizontal,
    FlipVertical,
    ColorAdjust,
    Tint,
    Monochrome,
    Equalizer,
    Compressor,
    NoiseReduction,
    HighPass,
    LowPass,
}

impl BuiltInEffect {
    pub const ALL: [Self; 15] = [
        Self::GaussianBlur,
        Self::Sharpen,
        Self::Denoise,
        Self::ChromaKey,
        Self::Vignette,
        Self::FlipHorizontal,
        Self::FlipVertical,
        Self::ColorAdjust,
        Self::Tint,
        Self::Monochrome,
        Self::Equalizer,
        Self::Compressor,
        Self::NoiseReduction,
        Self::HighPass,
        Self::LowPass,
    ];

    /// Имя в файле проекта. Менять нельзя: старые проекты перестанут находить эффект.
    pub const fn key(self) -> &'static str {
        match self {
            Self::GaussianBlur => "gaussian_blur",
            Self::Sharpen => "sharpen",
            Self::Denoise => "denoise",
            Self::ChromaKey => "chroma_key",
            Self::Vignette => "vignette",
            Self::FlipHorizontal => "flip_horizontal",
            Self::FlipVertical => "flip_vertical",
            Self::ColorAdjust => "color_adjust",
            Self::Tint => "tint",
            Self::Monochrome => "monochrome",
            Self::Equalizer => "equalizer",
            Self::Compressor => "compressor",
            Self::NoiseReduction => "noise_reduction",
            Self::HighPass => "high_pass",
            Self::LowPass => "low_pass",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effect| effect.key() == key)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::GaussianBlur => "Gaussian blur",
            Self::Sharpen => "Sharpen",
            Self::Denoise => "Noise removal",
            Self::ChromaKey => "Green screen",
            Self::Vignette => "Vignette",
            Self::FlipHorizontal => "Flip horizontally",
            Self::FlipVertical => "Flip vertically",
            Self::ColorAdjust => "Colour adjustments",
            Self::Tint => "Tint",
            Self::Monochrome => "Black & white",
            Self::Equalizer => "Equalizer",
            Self::Compressor => "Compressor",
            Self::NoiseReduction => "Noise reduction",
            Self::HighPass => "High-pass filter",
            Self::LowPass => "Low-pass filter",
        }
    }

    pub const fn category(self) -> EffectCategory {
        match self {
            Self::GaussianBlur
            | Self::Sharpen
            | Self::Denoise
            | Self::ChromaKey
            | Self::Vignette
            | Self::FlipHorizontal
            | Self::FlipVertical => EffectCategory::Effect,
            Self::ColorAdjust | Self::Tint | Self::Monochrome => EffectCategory::Color,
            Self::Equalizer
            | Self::Compressor
            | Self::NoiseReduction
            | Self::HighPass
            | Self::LowPass => EffectCategory::Sound,
        }
    }

    pub const fn target(self) -> EffectTarget {
        match self.category() {
            EffectCategory::Effect | EffectCategory::Color => EffectTarget::Picture,
            EffectCategory::Sound => EffectTarget::Sound,
        }
    }

    /// Ручки в порядке показа. Пустой список — эффект только включается и выключается.
    pub const fn parameters(self) -> &'static [EffectParameter] {
        use EffectUnit::{Decibels, Degrees, Hertz, Percent, Pixels, Ratio};
        const STRENGTH: EffectParameter = parameter("strength", "Amount", FULL, 50, Percent);
        match self {
            Self::GaussianBlur => const { &[parameter("radius", "Radius", (0, 200), 20, Pixels)] },
            Self::Sharpen | Self::Denoise | Self::Vignette | Self::Tint | Self::NoiseReduction => {
                const { &[STRENGTH] }
            }
            Self::ChromaKey => {
                const {
                    &[
                        // Оттенок ключа по цветовому кругу: 120 — зелёный, 240 — синий.
                        parameter("hue", "Key hue", (0, 359), 120, Degrees),
                        parameter("similarity", "Range", FULL, 30, Percent),
                        parameter("softness", "Softness", FULL, 10, Percent),
                    ]
                }
            }
            Self::FlipHorizontal | Self::FlipVertical | Self::Monochrome => &[],
            Self::ColorAdjust => {
                const {
                    &[
                        parameter("contrast", "Contrast", BOTH_WAYS, 0, Percent),
                        parameter("highlights", "Highlights", BOTH_WAYS, 0, Percent),
                        parameter("shadows", "Shadows", BOTH_WAYS, 0, Percent),
                        parameter("temperature", "Temperature", BOTH_WAYS, 0, Percent),
                        parameter("tint", "Tint", BOTH_WAYS, 0, Percent),
                    ]
                }
            }
            Self::Equalizer => {
                const {
                    &[
                        parameter("low", "Low", GAIN, 0, Decibels),
                        parameter("mid", "Mid", GAIN, 0, Decibels),
                        parameter("high", "High", GAIN, 0, Decibels),
                    ]
                }
            }
            Self::Compressor => {
                const {
                    &[
                        parameter("threshold", "Threshold", (-60, 0), -20, Decibels),
                        parameter("ratio", "Ratio", (1, 20), 4, Ratio),
                    ]
                }
            }
            Self::HighPass => {
                const { &[parameter("frequency", "Frequency", FREQUENCY, 100, Hertz)] }
            }
            Self::LowPass => {
                const { &[parameter("frequency", "Frequency", FREQUENCY, 8000, Hertz)] }
            }
        }
    }
}

/// Встроенный эффект с текущими значениями ручек. Значения всегда в пределах каталога.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectSettings {
    effect: BuiltInEffect,
    /// По одному значению на каждую ручку, в порядке каталога.
    values: Vec<i32>,
}

impl EffectSettings {
    /// Эффект с заводскими значениями.
    pub fn new(effect: BuiltInEffect) -> Self {
        Self {
            effect,
            values: effect
                .parameters()
                .iter()
                .map(|item| item.default)
                .collect(),
        }
    }

    /// Значения из файла. Отсутствующие ручки берут заводское значение, лишние пропускаются,
    /// выходящие за предел прижимаются к нему.
    pub fn restored(effect: BuiltInEffect, saved: &BTreeMap<String, i32>) -> Self {
        let mut settings = Self::new(effect);
        for (key, value) in saved {
            settings.set(key, *value);
        }
        settings
    }

    pub const fn effect(&self) -> BuiltInEffect {
        self.effect
    }

    /// Ручки вместе с текущими значениями.
    pub fn values(&self) -> impl Iterator<Item = (&'static EffectParameter, i32)> + '_ {
        self.effect
            .parameters()
            .iter()
            .zip(self.values.iter().copied())
    }

    /// Значение ручки по ключу. Неизвестный ключ — ошибка в коде, поэтому ноль виден сразу.
    pub fn value(&self, key: &str) -> i32 {
        let found = self.values().find(|(item, _)| item.key == key);
        debug_assert!(
            found.is_some(),
            "у эффекта {:?} нет ручки {key}",
            self.effect
        );
        found.map_or(0, |(_, value)| value)
    }

    /// Копия с одной изменённой ручкой.
    pub fn with_value(&self, key: &str, value: i32) -> Self {
        let mut changed = self.clone();
        changed.set(key, value);
        changed
    }

    fn set(&mut self, key: &str, value: i32) {
        let parameters = self.effect.parameters();
        if let Some(index) = parameters.iter().position(|item| item.key == key) {
            self.values[index] = value.clamp(parameters[index].min, parameters[index].max);
        }
    }
}

/// Встроенный переход между соседними клипами.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltInTransition {
    CrossDissolve,
    FadeThroughBlack,
    FadeThroughWhite,
    WipeLeft,
    WipeRight,
    SlideLeft,
    SlideRight,
    PushUp,
    CircleOpen,
    ZoomIn,
    Blur,
}

impl BuiltInTransition {
    pub const ALL: [Self; 11] = [
        Self::CrossDissolve,
        Self::FadeThroughBlack,
        Self::FadeThroughWhite,
        Self::WipeLeft,
        Self::WipeRight,
        Self::SlideLeft,
        Self::SlideRight,
        Self::PushUp,
        Self::CircleOpen,
        Self::ZoomIn,
        Self::Blur,
    ];

    /// Имя в файле проекта, менять нельзя.
    pub const fn key(self) -> &'static str {
        match self {
            Self::CrossDissolve => "cross_dissolve",
            Self::FadeThroughBlack => "fade_black",
            Self::FadeThroughWhite => "fade_white",
            Self::WipeLeft => "wipe_left",
            Self::WipeRight => "wipe_right",
            Self::SlideLeft => "slide_left",
            Self::SlideRight => "slide_right",
            Self::PushUp => "push_up",
            Self::CircleOpen => "circle_open",
            Self::ZoomIn => "zoom_in",
            Self::Blur => "blur",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.key() == key)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CrossDissolve => "Cross dissolve",
            Self::FadeThroughBlack => "Fade to black",
            Self::FadeThroughWhite => "Fade to white",
            Self::WipeLeft => "Wipe left",
            Self::WipeRight => "Wipe right",
            Self::SlideLeft => "Slide left",
            Self::SlideRight => "Slide right",
            Self::PushUp => "Push up",
            Self::CircleOpen => "Circle",
            Self::ZoomIn => "Zoom",
            Self::Blur => "Blur",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalogue_is_consistent() {
        let keys: HashSet<_> = BuiltInEffect::ALL.iter().map(|item| item.key()).collect();
        assert_eq!(keys.len(), BuiltInEffect::ALL.len());
        for effect in BuiltInEffect::ALL {
            assert_eq!(BuiltInEffect::from_key(effect.key()), Some(effect));
            let names: HashSet<_> = effect.parameters().iter().map(|item| item.key).collect();
            assert_eq!(names.len(), effect.parameters().len(), "{effect:?}");
            for item in effect.parameters() {
                assert!(item.min < item.max, "{effect:?}/{}", item.key);
                assert!((item.min..=item.max).contains(&item.default));
            }
        }
        for transition in BuiltInTransition::ALL {
            assert_eq!(
                BuiltInTransition::from_key(transition.key()),
                Some(transition)
            );
        }
    }

    #[test]
    fn values_stay_within_limits_and_survive_partial_files() {
        let compressor = EffectSettings::new(BuiltInEffect::Compressor);
        assert_eq!(compressor.value("ratio"), 4);
        assert_eq!(compressor.with_value("ratio", 900).value("ratio"), 20);
        let saved = BTreeMap::from([("threshold".to_owned(), -500), ("magic".to_owned(), 1)]);
        let restored = EffectSettings::restored(BuiltInEffect::Compressor, &saved);
        assert_eq!(restored.value("threshold"), -60);
        assert_eq!(
            restored.value("ratio"),
            4,
            "ручки нет в файле — заводское значение"
        );
    }
}
