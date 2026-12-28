//! Как убирать шум: раздел `[noise]` файла настроек.
use crate::preferences::described::described;
use media_engine::denoise::{NEIGHBOURS, NoiseLook};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct NoiseSettings {
        /// Сколько кадров смотреть с каждой стороны. Больше — чище и дольше.
        #[setting(choice().within(Self::FRAMES).on(SettingsPage::Noise))]
        pub frames: u32,
        /// С какой силой чистка включается, в процентах.
        #[setting(choice().within(Self::STRENGTHS).on(SettingsPage::Noise))]
        pub strength: u8,
    }
}

impl NoiseSettings {
    pub const FRAMES: RangeInclusive<u32> = NEIGHBOURS;
    /// Ноль — это выключенная чистка, поэтому включаться с нулём она не может.
    pub const STRENGTHS: RangeInclusive<u32> = 1..=100;

    pub fn look(self) -> NoiseLook {
        NoiseLook {
            neighbours: self.frames,
        }
        .limited()
    }

    pub fn strength(self) -> u8 {
        self.strength.clamp(1, 100)
    }
}

impl Default for NoiseSettings {
    fn default() -> Self {
        Self {
            frames: NoiseLook::default().neighbours,
            strength: 100,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_limited() {
        let settings: NoiseSettings = toml::from_str("frames = 90\nstrength = 0").unwrap();
        assert_eq!(settings.look().neighbours, *NoiseSettings::FRAMES.end());
        assert_eq!(settings.strength(), 1);
        assert_eq!(NoiseSettings::default().look(), NoiseLook::default());
        // Опечатка не теряется молча.
        assert!(toml::from_str::<NoiseSettings>("frame = 3").is_err());
    }
}
