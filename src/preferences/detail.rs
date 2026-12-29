//! Как прибавлять детали: раздел `[detail]` файла настроек. Размер, качество и сила — то, с чем детали включаются;
//! у клипа их потом меняют.
use super::described::described;
use media_engine::detail::{CALM, DetailLook, DetailQuality, DetailSize, LONGEST};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct DetailSettings {
        /// Во сколько раз крупнее становится картинка у новой прибавки деталей.
        #[setting(choice().on(SettingsPage::Detail))]
        pub size: DetailSize,
        /// Чем прибавлять детали: быстро или правдивее и дольше.
        #[setting(choice().on(SettingsPage::Detail))]
        pub quality: DetailQuality,
        /// С какой силой детали включаются, в процентах.
        #[setting(choice().within(Self::STRENGTHS).on(SettingsPage::Detail))]
        pub strength: u8,
        /// По скольким соседним кадрам с каждой стороны успокаивать дрожь. Ноль — не успокаивать.
        #[setting(choice().within(Self::CALMS).on(SettingsPage::Detail))]
        pub calm: u32,
        /// Длиннее этого готовый кадр не станет, в точках.
        #[setting(choice().within(Self::SIDES).on(SettingsPage::Detail))]
        pub longest: u32,
    }
}

impl DetailSettings {
    pub const CALMS: RangeInclusive<u32> = CALM;
    pub const SIDES: RangeInclusive<u32> = LONGEST;
    /// Ноль — это выключенные детали, поэтому включаться с нулём они не могут.
    pub const STRENGTHS: RangeInclusive<u32> = 1..=100;

    /// Как считать. Размер и качество каждый клип выбирает сам.
    pub fn look(self) -> DetailLook {
        DetailLook {
            size: self.size,
            quality: self.quality,
            calm: self.calm,
            longest: self.longest,
            clean: None,
        }
        .limited()
    }

    pub fn strength(self) -> u8 {
        self.strength.clamp(1, 100)
    }
}

impl Default for DetailSettings {
    fn default() -> Self {
        let look = DetailLook::default();
        Self {
            size: look.size,
            quality: look.quality,
            strength: 100,
            calm: look.calm,
            longest: look.longest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_limited() {
        let text = "calm = 90\nlongest = 1\nstrength = 0\nquality = \"best\"";
        let settings: DetailSettings = toml::from_str(text).unwrap();
        let look = settings.look();
        assert_eq!(look.calm, *DetailSettings::CALMS.end());
        assert_eq!(look.longest, *DetailSettings::SIDES.start());
        assert_eq!(look.quality, DetailQuality::Best);
        assert_eq!(settings.strength(), 1);
        assert_eq!(DetailSettings::default().look(), DetailLook::default());
        // Опечатка не теряется молча.
        assert!(toml::from_str::<DetailSettings>("size = \"huge\"").is_err());
    }
}
