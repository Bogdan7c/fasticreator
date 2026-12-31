//! Сохраняет ли программа проект сама и почему началась запись. Об этом говорят и настройки, и хозяин файла проекта.
use std::time::Duration;

/// Сохраняет ли программа сама и как часто, пока есть что сохранять. Выбирает человек, хранят настройки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Autosaving {
    pub is_on: bool,
    pub every: Duration,
}

// Почему началась запись: от этого зависит, показывать ли подтверждение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    // Пользователь попросил сохранить.
    User,
    // Сработало автоматическое сохранение.
    Autosave,
}
