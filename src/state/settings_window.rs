//! Окно настроек: открыто ли оно, на какой странице и что известно о кеше.
use crate::engine::cache_care::CacheUsage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Playback,
    Tracking,
    Storage,
}

impl SettingsPage {
    pub const ALL: [Self; 4] = [Self::General, Self::Playback, Self::Tracking, Self::Storage];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Playback => "Playback",
            Self::Tracking => "Tracking",
            Self::Storage => "Storage",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SettingsWindow {
    is_open: bool,
    pub page: SettingsPage,
    /// Сколько места занял кеш. `None` — диск ещё не обошли.
    pub cache: Option<CacheUsage>,
}

impl SettingsWindow {
    pub fn open(&mut self) {
        self.is_open = true;
    }

    pub fn close(&mut self) {
        self.is_open = false;
    }

    pub const fn is_open(&self) -> bool {
        self.is_open
    }
}
