//! Что открыто на странице «Connections». К проекту и к правам это не относится: закрыли окно настроек — забыли.
use crate::session::door::Profile;
use protocol::{ConnectorId, Revision, Secret};
use std::time::SystemTime;

#[derive(Debug, Clone, Default)]
pub struct ConnectionsPage {
    /// Раскрытая карточка.
    pub open: Option<ConnectorId>,
    /// Кого заводят, пока форма открыта.
    pub adding: Option<Profile>,
    pub name: String,
    /// Набранный адрес страницы.
    pub address: String,
    /// Секрет, который ещё не забрали. Показывают его один раз.
    pub secret: Option<NewSecret>,
    /// Почему последняя просьба не прошла.
    pub problem: Option<String>,
    /// Чьи правки отменяют.
    pub undoing: Option<Undoing>,
}

/// Раскрытый список правок программы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undoing {
    pub connector: ConnectorId,
    /// Почему последняя отмена не прошла.
    pub problem: Option<String>,
}

/// Правки программы, которые ещё стоят в показанной ветке, от новых к старым.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorPast {
    pub connector: ConnectorId,
    /// Как зовут ветку.
    pub variant: String,
    pub edits: Vec<StandingEdit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandingEdit {
    /// По ней правку и называют ядру.
    pub revision: Revision,
    pub words: String,
    pub made_at: Option<SystemTime>,
    /// Чего она коснулась, одной строкой. Пусто — назвать нечего.
    pub touched: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSecret {
    pub connector: ConnectorId,
    pub secret: Secret,
}
