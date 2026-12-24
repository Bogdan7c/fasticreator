//! Чем рисуют плавные кадры: одно и то же для окна, помощника и экспорта. С другим рецептом нашлись бы не те
//! кадры.
use super::shelves::smooth_folder;
use media_engine::smooth::{SmoothLook, SmoothShelf};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct SmoothRecipe {
    pub(crate) look: SmoothLook,
    /// Какую долю кадра открыт затвор.
    pub(crate) shutter: f32,
}

impl SmoothRecipe {
    pub(crate) fn of(shelf: &SmoothShelf) -> Self {
        Self {
            look: shelf.look(),
            shutter: shelf.shutter(),
        }
    }

    /// Полка программы с кадрами, нарисованными так.
    pub(crate) fn shelf(self) -> SmoothShelf {
        SmoothShelf::open(smooth_folder(), self.look, self.shutter)
    }
}
