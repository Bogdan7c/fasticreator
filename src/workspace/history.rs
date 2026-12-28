//! Сколько отмен помнить: раздел `[history]` файла настроек. Своего поля в окне нет: обычной истории хватает.
use crate::editor::HistoryLimits;
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroUsize, ops::RangeInclusive};

const MEGABYTE: usize = 1 << 20;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct HistorySettings {
        /// Сколько состояний проекта хранить вместе с нынешним.
        #[setting(choice().within(Self::STATES).after_restart())]
        pub states: u32,
        /// Сколько памяти им можно занять. Общее у соседних состояний считается один раз.
        #[setting(choice().within(Self::MEGABYTES).after_restart())]
        pub megabytes: u32,
    }
}

impl HistorySettings {
    /// Одно состояние — это нынешнее, и отменять было бы нечего.
    pub const STATES: RangeInclusive<u32> = 2..=10_000;
    pub const MEGABYTES: RangeInclusive<u32> = 16..=65_536;

    /// Числа за краем из файла встают на край.
    pub fn limits(self) -> HistoryLimits {
        let states = self
            .states
            .clamp(*Self::STATES.start(), *Self::STATES.end());
        let megabytes = self
            .megabytes
            .clamp(*Self::MEGABYTES.start(), *Self::MEGABYTES.end());
        HistoryLimits {
            states: NonZeroUsize::new(states as usize).unwrap_or(NonZeroUsize::MIN),
            bytes: megabytes as usize * MEGABYTE,
        }
    }
}

impl Default for HistorySettings {
    fn default() -> Self {
        let usual = HistoryLimits::default();
        Self {
            states: u32::try_from(usual.states.get()).unwrap_or(u32::MAX),
            megabytes: u32::try_from(usual.bytes / MEGABYTE).unwrap_or(u32::MAX),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_settings_are_the_limits_of_the_document() {
        assert_eq!(
            HistorySettings::default().limits(),
            HistoryLimits::default()
        );
    }

    #[test]
    fn silly_numbers_stand_on_the_edge() {
        let read =
            |text: &str| toml::from_str::<HistorySettings>(text).map(HistorySettings::limits);
        let least = read("states = 0\nmegabytes = 0").unwrap();
        assert_eq!((least.states.get(), least.bytes), (2, 16 * MEGABYTE));
        let most = read("states = 4000000000\nmegabytes = 4000000000").unwrap();
        assert_eq!((most.states.get(), most.bytes), (10_000, 65_536 * MEGABYTE));
    }
}
