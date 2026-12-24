//! Окно настроек: открыто ли оно, на какой странице и что известно о кеше.
use crate::engine::cache_care::CacheUsage;
use media_engine::films::FilmFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Playback,
    RenderCache,
    Storage,
    Tracking,
}

impl SettingsPage {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Playback,
        Self::RenderCache,
        Self::Storage,
        Self::Tracking,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Playback => "Playback",
            Self::RenderCache => "Render cache",
            Self::Tracking => "Tracking",
            Self::Storage => "Storage",
        }
    }
}

/// Как идут пробы форматов.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measuring {
    /// Какой пробуют сейчас. `None` — ждут, пока видеокарта освободится.
    pub format: Option<FilmFormat>,
    /// Сколько осталось вместе с ним.
    pub left: usize,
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
