//! Какие куски файлов надо вычистить монтажу.
use super::{CleanShelf, NoiseLook};
use crate::{
    copies::CopyNeed,
    time::MediaRange,
    timeline::{MediaSegment, Timeline},
};
use serde::{Deserialize, Serialize};

/// Чистка картинки клипа.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseCleaning {
    /// Где лежит чистый материал и как его чистили.
    pub shelf: CleanShelf,
    /// Сколько от чистого взять, в процентах: остальное — оригинал со своим зерном.
    pub percent: u8,
}

/// То же без полки: чем один вычищенный материал отличается от другого.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CleanMark {
    pub look: NoiseLook,
    pub percent: u8,
}

impl NoiseCleaning {
    pub const fn mark(&self) -> CleanMark {
        CleanMark {
            look: self.shelf.look(),
            percent: self.percent,
        }
    }

    /// Чистка по её описанию.
    pub fn marked(shelf: &CleanShelf, mark: CleanMark) -> Self {
        Self {
            shelf: shelf.with_look(mark.look),
            percent: mark.percent,
        }
    }
}

/// Куски чистого материала, которых ждёт один клип.
pub type CleanNeed = CopyNeed<NoiseLook>;

impl Timeline {
    /// Что надо вычистить, чтобы показать отрезок `span`.
    pub fn footage_to_clean(&self, span: MediaRange) -> Vec<CleanNeed> {
        self.footage_to_copy(span, &|segment: &MediaSegment| {
            Some(segment.cleaning()?.shelf.look())
        })
    }
}
