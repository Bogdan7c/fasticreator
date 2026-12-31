//! Окно настроек: открыто ли оно, на какой странице и что известно о кеше.
use super::connections::ConnectionsPage;
use crate::engine::cache_care::CacheUsage;
pub use crate::preferences::SettingsPage;
use media_engine::films::{FilmFormat, FilmTrial};

/// Проба записи, которую владелец описал сам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeCheck {
    /// Ждёт, пока видеокарта освободится.
    Waiting,
    Working,
    Works(FilmTrial),
    /// Кодер отказал: такой записи этот компьютер не делает.
    Fails(String),
    /// Проба не дошла до конца. Годится ли запись, по-прежнему неизвестно.
    Unfinished(String),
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
