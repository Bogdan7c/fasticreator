//! Как проверять отрезок по исходникам: раздел `[originals]` файла настроек.
use crate::model::time::{TICKS_PER_SECOND, Time};
use crate::preferences::described::described;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct OriginalsSettings {
        /// Сколько секунд вокруг плейхеда брать, если ничего не выделено.
        #[setting(choice().within(Self::SECONDS).on(SettingsPage::Playback))]
        pub seconds: u32,
        /// Проигрывать ли отрезок, как только он готов.
        #[setting(choice().on(SettingsPage::Playback))]
        pub play_when_ready: bool,
        /// Повторять ли его по кругу.
        #[setting(choice().on(SettingsPage::Playback))]
        pub repeat: bool,
    }
}

impl OriginalsSettings {
    pub const SECONDS: RangeInclusive<u32> = 1..=60;

    /// Число за краем из файла встаёт на край.
    pub fn length(&self) -> Time {
        let seconds = self
            .seconds
            .clamp(*Self::SECONDS.start(), *Self::SECONDS.end());
        Time::from_ticks(i64::from(seconds) * TICKS_PER_SECOND)
    }
}

impl Default for OriginalsSettings {
    fn default() -> Self {
        Self {
            seconds: 6,
            play_when_ready: true,
            repeat: true,
        }
    }
}
