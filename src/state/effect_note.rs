//! Пояснения под именем эффекта: проверяется, не успевает за кадром, выключен или устарел.
pub use crate::effect_library::EffectAction;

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
