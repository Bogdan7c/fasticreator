//! Куда смотрит окно.
//!
//! Документ о взгляде не знает: окно называет своё место в каждом запросе. Открыть составной клип, другой вид графики или
//! формат кадра — это перейти, а не изменить проект.

use super::sequence::SequenceTrail;
use crate::model::{
    project::{Place, Project, SequenceId},
    window_view::{PreviewQuality, WindowView},
};
use protocol::VariantId;

/// Откуда смотрят: ветка проекта и место в ней. С ним уходит просьба службе, и по нему же ложится ответ: пока та считала,
/// человек мог открыть и другой монтаж, и другую ветку.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seat {
    pub variant: VariantId,
    pub place: Place,
}

impl Seat {
    /// То же место другими глазами: в той же ветке, но в ближайшем виде или формате.
    #[must_use]
    pub const fn at(self, place: Place) -> Self {
        Self { place, ..self }
    }

    /// Виден ли отсюда монтаж, на который смотрели с `other`.
    pub fn sees_montage_of(self, other: Self) -> bool {
        self.variant == other.variant && self.place.sequence == other.place.sequence
    }
}

/// Открытое место, дорога к нему, то, каким оставили каждый монтаж, и качество просмотра.
#[derive(Debug, Clone, Default)]
pub struct ClientView {
    place: Place,
    trail: SequenceTrail,
    preview_quality: PreviewQuality,
}

impl ClientView {
    pub const fn place(&self) -> Place {
        self.place
    }

    pub const fn preview_quality(&self) -> PreviewQuality {
        self.preview_quality
    }

    pub const fn draw_in(&mut self, quality: PreviewQuality) {
        self.preview_quality = quality;
    }

    /// Что из взгляда проект помнит между запусками.
    pub const fn kept(&self) -> WindowView {
        WindowView {
            preview_quality: self.preview_quality,
        }
    }

    pub const fn trail(&self) -> &SequenceTrail {
        &self.trail
    }

    pub const fn trail_mut(&mut self) -> &mut SequenceTrail {
        &mut self.trail
    }

    /// Смотреть теперь отсюда. Дорога догоняет место в [`Self::catch_up`]: перед этим интерфейс ещё запомнит, каким он
    /// оставил прежний монтаж.
    pub const fn stand_at(&mut self, place: Place) {
        self.place = place;
    }

    /// Приводит дорогу к открытому месту. `document` — чтение оттуда. Отдаёт монтаж, из которого ушли, если он сменился.
    pub fn catch_up(&mut self, document: &Project) -> Option<SequenceId> {
        let left = self.trail.current();
        self.trail.follow(document);
        (self.trail.current() != left).then_some(left)
    }
}
