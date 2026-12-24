//! Пояснения под именем эффекта: проверяется, не успевает за кадром, выключен или устарел.
use crate::model::ids::{EffectId, MotionId, TransitionId};
use property::Id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectNote {
    pub text: String,
    /// Подробности: видны под мышью.
    pub details: Option<String>,
    /// Что с этим можно сделать прямо здесь.
    pub action: Option<EffectAction>,
}

impl EffectNote {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            details: None,
            action: None,
        }
    }
}

/// Эффект, о котором просят.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectSubject {
    /// Стоит на клипе.
    Placed(EffectId),
    /// Соединяет два клипа.
    Joining(TransitionId),
    /// Приводит или уводит клип на свободном краю.
    OnEdge(MotionId),
    /// Лежит в библиотеке.
    Library(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectAction {
    /// Повторить оборвавшуюся пробу.
    CheckAgain,
    /// Взять версию из библиотеки.
    Update,
    /// То же для всех таких эффектов проекта.
    UpdateEverywhere,
    /// Положить копию из проекта в библиотеку.
    SaveToLibrary,
    /// Сделать из него свой эффект и открыть его файлы.
    DuplicateAndEdit,
    ViewSource,
    Export,
}

impl EffectAction {
    /// Правит ли действие сам монтаж: на запертой дорожке такие недоступны.
    pub const fn changes_the_clip(self) -> bool {
        match self {
            // Копия встаёт на клип вместо оригинала.
            Self::Update | Self::DuplicateAndEdit => true,
            // Запертые дорожки обновление обходит само.
            Self::UpdateEverywhere
            | Self::CheckAgain
            | Self::SaveToLibrary
            | Self::ViewSource
            | Self::Export => false,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::CheckAgain => "Check again",
            Self::Update => "Update",
            Self::UpdateEverywhere => "Update everywhere",
            Self::SaveToLibrary => "Save to library",
            Self::DuplicateAndEdit => "Duplicate and edit",
            Self::ViewSource => "View source",
            Self::Export => "Export effect…",
        }
    }
}
