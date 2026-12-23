//! Пояснение под именем эффекта: проверяется, не успевает за кадром или выключен.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectNote {
    pub text: String,
    /// Что с этим можно сделать прямо здесь.
    pub action: Option<NoteAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteAction {
    CheckAgain,
}

impl EffectNote {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            action: None,
        }
    }
}
