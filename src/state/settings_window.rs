//! Окно настроек: открыто ли оно, на какой странице и что известно о кеше.
use super::connections::ConnectionsPage;
use crate::engine::cache_care::CacheUsage;
use media_engine::films::{FilmFormat, FilmTrial};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsPage {
    #[default]
    General,
    Timeline,
    Playback,
    RenderCache,
    Proxies,
    Storage,
    Tracking,
    ObjectMasks,
    Noise,
    Detail,
    SmoothMotion,
    Connections,
    Diagnostics,
}

impl SettingsPage {
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Timeline,
        Self::Playback,
        Self::RenderCache,
        Self::Proxies,
        Self::Storage,
        Self::Tracking,
        Self::ObjectMasks,
        Self::Noise,
        Self::Detail,
        Self::SmoothMotion,
        Self::Connections,
        Self::Diagnostics,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Timeline => "Timeline",
            Self::Playback => "Playback",
            Self::RenderCache => "Render cache",
            Self::Proxies => "Proxies",
            Self::Tracking => "Tracking",
            Self::ObjectMasks => "Object masks",
            Self::Noise => "Noise removal",
            Self::Detail => "Detail",
            Self::SmoothMotion => "Smooth motion",
            Self::Storage => "Storage",
            Self::Connections => "Connections",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

/// Проба записи, которую владелец описал сам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeCheck {
    /// Ждёт, пока видеокарта освободится.
    Waiting,
    Working,
    Works(FilmTrial),
    Fails(String),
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
    pub connections: ConnectionsPage,
}

impl SettingsWindow {
    pub fn open(&mut self) {
        self.is_open = true;
    }

    pub fn close(&mut self) {
        self.is_open = false;
        // Вместе с окном уходит и показанный секрет: на экране ему лежать незачем.
        self.connections = ConnectionsPage::default();
    }

    pub const fn is_open(&self) -> bool {
        self.is_open
    }
}
