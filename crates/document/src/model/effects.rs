//! Встроенные эффекты.
//!
//! Что за эффект и какие у него ручки, описано в крейте `effect-catalog`.

use effect_catalog::{Effect, Role, Settings, built_in};
use property::Id;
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
    /// Переход между клипами.
    Transition,
}

/// Название раздела, эффекты которого лежат на вкладке «Color».
const COLOR: &str = "Color";

impl EffectCategory {
    pub fn of(effect: &Effect) -> Self {
        match effect.target() {
            _ if effect.role() == Role::Cut => Self::Transition,
            EffectTarget::Sound => Self::Sound,
            EffectTarget::Picture if effect.category() == COLOR => Self::Color,
            EffectTarget::Picture => Self::Effect,
        }
    }
}

/// Встроенный эффект. Описан он файлом, как любой другой; здесь — то, что программа знает о нём
/// сверх описания: рисунок плитки и перевод на язык движка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltInEffect {
    GaussianBlur,
    Sharpen,
    Denoise,
    ChromaKey,
    Vignette,
    FlipHorizontal,
    FlipVertical,
    Correction,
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
        Self::Correction,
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
            Self::Correction => "correction",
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
    }
}
