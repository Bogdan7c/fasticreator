//! Эффекты целой звуковой дорожки: один эквалайзер на весь голос, а не на каждый клип.
//!
//! Ручки здесь без ключевых кадров: движение во времени остаётся клипам и слоям эффектов.
use super::creative::missing_place;
use super::{ClipOpError, EditOutcome, Project, Track, TrackKind};
use crate::model::creative::EffectPlacement;
use crate::model::creative::{EffectKind, EffectStack};
use crate::model::effects::EffectTarget;
use crate::model::ids::{EffectId, TrackId};

/// Что сделать с эффектами дорожки.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackEffectChange {
    Add(EffectKind),
    Switch { effect: EffectId, enabled: bool },
    Adjust { effect: EffectId, kind: EffectKind },
    Remove(EffectId),
}

impl Track {
    /// Эффекты в порядке применения. У дорожек без звука их не бывает.
    pub fn effects(&self) -> &EffectStack {
        &self.effects
    }
}

impl Project {
    pub(crate) fn change_track_effects(
        &mut self,
        track: TrackId,
        change: TrackEffectChange,
    ) -> Result<EditOutcome, ClipOpError> {
        let ids = &mut self.ids;
        let mut tracks = self.montage.tracks.iter_mut();
        let track = tracks
            .find(|known| known.id == track)
            .ok_or(ClipOpError::TrackNotFound)?;
        if track.kind != TrackKind::Audio {
            return Err(ClipOpError::TrackKindMismatch);
        }
        let changes_sound = |kind: &EffectKind| kind.target() == Some(EffectTarget::Sound);
        let effects = &mut track.effects;
        let (effect, changed) = match change {
            TrackEffectChange::Add(kind) | TrackEffectChange::Adjust { kind, .. }
                if !changes_sound(&kind) =>
            {
                return Err(ClipOpError::EffectUnsupportedForClip);
            }
            TrackEffectChange::Add(kind) => {
                let placed = effects.place(ids.effect(), kind, EffectPlacement::Last);
                return placed.map(|()| EditOutcome::Changed).map_err(missing_place);
            }
            TrackEffectChange::Switch { effect, enabled } => {
                (effect, effects.set_enabled(effect, enabled))
            }
            TrackEffectChange::Adjust { effect, kind } => {
                (effect, effects.replace_kind(effect, kind))
            }
            TrackEffectChange::Remove(effect) => (effect, effects.remove(effect).map(|_| true)),
        };
        match changed.ok_or(ClipOpError::EffectNotFound { effect })? {
            true => Ok(EditOutcome::Changed),
            false => Ok(EditOutcome::Unchanged),
        }
    }
}

#[cfg(test)]
#[path = "track_effects_tests.rs"]
mod tests;
