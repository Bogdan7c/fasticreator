//! Встроенные эффекты и переходы.
//!
//! Что за эффект и какие у него ручки, описано в крейте `effect-catalog`.

use effect_catalog::{Effect, Id, Settings, built_in};
use std::sync::{Arc, LazyLock};

pub use effect_catalog::EffectTarget;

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

/// Встроенный эффект. Описан он файлом, как любой другой; здесь — то, что программа знает о нём
/// сверх описания: рисунок плитки, вкладка и перевод на язык движка.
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

/// Описания в порядке [`BuiltInEffect::ALL`].
static DESCRIBED: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| {
    let described = |effect: BuiltInEffect| {
        let known = Id::new(effect.key()).and_then(built_in::effect);
        debug_assert!(known.is_some(), "нет описания {}", effect.key());
        known.map(Arc::clone)
    };
    BuiltInEffect::ALL
        .into_iter()
        .filter_map(described)
        .collect()
});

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

    pub fn label(self) -> &'static str {
        self.description().name()
    }

    /// Описание из каталога: название, ручки, их пределы.
    pub fn description(self) -> &'static Arc<Effect> {
        &DESCRIBED[self as usize]
    }

    /// Эффект с заводскими значениями.
    pub fn settings(self) -> Settings {
        Settings::new(Arc::clone(self.description()))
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
            assert_eq!(effect.description().id().as_str(), effect.key());
        }
        for transition in BuiltInTransition::ALL {
            assert_eq!(
                BuiltInTransition::from_key(transition.key()),
                Some(transition)
            );
        }
    }
}
