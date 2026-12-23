//! Готовая плитка эффекта: какие текстуры рисовать.
use egui::TextureId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectTile {
    /// Картинка без эффекта для левой половины.
    pub before: Option<TextureId>,
    pub after: TextureId,
}
