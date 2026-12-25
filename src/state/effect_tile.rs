//! Плитка эффекта или таблицы цвета: какие текстуры рисовать и что не вышло.
use crate::effect_library::LutKey;
use crate::model::project::TemplateMark;
use effect_catalog::Fingerprint;
use egui::TextureId;

/// Что изображено. Правка файла меняет ключ, поэтому старая картинка к новой версии не пристанет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TileKey {
    Effect(Fingerprint),
    Lut(LutKey),
    /// Рисунок по отпечатку его файла.
    Drawing(u64),
    /// Шаблон: другое издание рисуется заново.
    Template(TemplateMark),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectTile {
    Drawn {
        /// Картинка без эффекта для левой половины.
        before: Option<TextureId>,
        after: TextureId,
    },
    /// Файл негоден; причина — словами для человека.
    Refused(String),
}
