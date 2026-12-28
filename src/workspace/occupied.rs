//! Как таймлайн поступает с занятым местом: раздел `[occupied]` файла настроек.
use crate::model::project::OccupiedSpot;
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// Куда девается клип, если место занято.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OccupiedChoice {
    #[default]
    FreeTrack,
    Replace,
}

impl OccupiedChoice {
    pub const ALL: [Self; 2] = [Self::FreeTrack, Self::Replace];

    pub const fn label(self) -> &'static str {
        match self {
            Self::FreeTrack => "Moves to a free track",
            Self::Replace => "Replaces what is there",
        }
    }

    pub const fn spot(self) -> OccupiedSpot {
        match self {
            Self::FreeTrack => OccupiedSpot::GoesAside,
            Self::Replace => OccupiedSpot::Replaces,
        }
    }
}

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct OccupiedSettings {
        /// Куда девается клип, который ведут на занятое место.
        #[setting(choice().on(SettingsPage::Timeline))]
        pub clip: OccupiedChoice,
        /// На сколько точек экрана можно заехать на соседа, чтобы клип встал к нему вплотную, а не ушёл
        /// на другую дорожку. Ноль — никогда.
        #[setting(choice().within(Self::PRESSES).on(SettingsPage::Timeline))]
        pub press_within: f32,
    }
}

impl OccupiedSettings {
    /// Дальше сотни точек это уже не промах руки.
    pub const PRESSES: RangeInclusive<f32> = 0.0..=100.0;

    /// Нелепое число из файла прижато к пределу.
    pub fn press_within(&self) -> f32 {
        if self.press_within.is_finite() {
            let limits = Self::PRESSES;
            self.press_within.clamp(*limits.start(), *limits.end())
        } else {
            Self::default().press_within
        }
    }
}

impl Default for OccupiedSettings {
    fn default() -> Self {
        Self {
            clip: OccupiedChoice::default(),
            press_within: 24.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silly_numbers_are_clamped_and_words_are_read() {
        let read = |text: &str| toml::from_str::<OccupiedSettings>(text).unwrap();
        for (written, pressed) in [("-5.0", 0.0), ("1e9", 100.0), ("nan", 24.0), ("30.0", 30.0)] {
            let settings = read(&format!("press_within = {written}"));
            assert_eq!(settings.press_within(), pressed, "{written}");
            assert_eq!(settings.clip.spot(), OccupiedSpot::GoesAside);
        }
        assert_eq!(
            read("clip = \"replace\"").clip.spot(),
            OccupiedSpot::Replaces
        );
    }
}
