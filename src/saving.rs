//! Сохраняет ли программа проект сама и почему началась запись. Об этом говорят и настройки, и хозяин файла проекта.
use std::time::Duration;

/// Сохраняет ли программа сама и как часто, пока есть что сохранять. Выбирает человек, хранят настройки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Autosaving {
    pub is_on: bool,
    pub every: Duration,
}

/// Кладёт ли программа страховочные копии работы, которой нет в её файле, и как часто. Выбирает человек, хранят настройки.
///
/// С автосохранением это не одно и то же. То пишет в файл человека, и отказаться от него — право человека. А копия лежит в стороне: отказавшись
/// писать в файл, терять работу никто не соглашался.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafetyCopies {
    pub is_on: bool,
    pub every: Duration,
}

impl SafetyCopies {
    /// Их не кладут вовсе.
    pub const OFF: Self = Self {
        is_on: false,
        every: Duration::MAX,
    };
}

/// Сколько хранить копию работы, сохранять которую человек отказался. Выбирает он же, хранят настройки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepsDiscarded {
    /// Сколько лежит копия работы, от которой отказались.
    pub for_at_least: Duration,
    /// Сколько ещё ждут, когда срок вышел: часы, которые ушли вперёд, успеют вернуться.
    pub then_waits: Duration,
}

impl KeepsDiscarded {
    /// Всегда. Так живут, пока не сказали иного.
    pub const FOREVER: Self = Self {
        for_at_least: Duration::MAX,
        then_waits: Duration::MAX,
    };
}

// Почему началась запись: от этого зависит, показывать ли подтверждение.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    // Пользователь попросил сохранить.
    User,
    // Сработало автоматическое сохранение.
    Autosave,
}
