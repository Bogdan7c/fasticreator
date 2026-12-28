//! Каким эффект показан на своей плитке.
use crate::{Effect, KnobValues, Settings};
use std::sync::Arc;

/// Картинка, на которой эффект виден лучше всего.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scene {
    #[default]
    Landscape,
    /// Человек на зелёном фоне: для эффектов, которые вырезают цвет.
    GreenScreen,
    /// Пейзаж с шумом камеры.
    Grain,
}

/// Одна или две половины.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Comparison {
    #[default]
    After,
    /// Слева картинка без эффекта: иначе тонкую разницу не заметить.
    BeforeAndAfter,
}

/// На середине переход виден лучше всего.
pub(crate) const HALFWAY: f32 = 0.5;

/// Плитка из описания. Без неё — пейзаж и заводские значения.
#[derive(Debug, Clone)]
pub struct Tile {
    pub scene: Scene,
    pub comparison: Comparison,
    /// На какой доле пути показан переход.
    pub progress: f32,
    /// Значения ручек, при которых эффект заметен на маленькой картинке.
    pub(crate) values: KnobValues,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            scene: Scene::default(),
            comparison: Comparison::default(),
            progress: HALFWAY,
            values: KnobValues::new(),
        }
    }
}

impl Effect {
    pub const fn tile(&self) -> &Tile {
        &self.tile
    }

    /// Настройки, с которыми эффект рисует свою плитку.
    pub fn tile_settings(self: &Arc<Self>) -> Settings {
        Settings::restored(Arc::clone(self), self.tile.values.clone())
    }
}
