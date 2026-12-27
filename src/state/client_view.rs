//! Куда смотрит окно.
//!
//! Документ о взгляде не знает: окно называет своё место в каждом запросе. Открыть составной клип, другой вид графики или
//! формат кадра — это перейти, а не изменить проект.

use super::sequence::SequenceTrail;
use crate::model::project::{Place, Project, SequenceId};

/// Открытое место, дорога к нему и то, каким оставили каждый монтаж.
#[derive(Debug, Clone, Default)]
pub struct ClientView {
    place: Place,
    trail: SequenceTrail,
}

impl ClientView {
    pub const fn place(&self) -> Place {
        self.place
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
