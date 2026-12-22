//! Скорость клипа вместе с соседями: ускорение не оставляет дыру, замедление никого не накрывает.

use super::{Clip, ClipOpError, EditOutcome, GapPolicy, LinkPolicy, Project, Speed, TrackKind};
use crate::model::ids::{ClipId, TrackId};
use crate::model::time::Time;
use std::collections::HashMap;

/// Как соседи по дорожке встречают новую длину клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Neighbors {
    /// Едут следом в обе стороны: дорожка остаётся такой же плотной.
    Follow,
    /// Стоят, пока клип в них не упрётся; тогда отъезжают ровно настолько, чтобы освободить место.
    GiveWay,
    /// Не двигаются: звуки одной дорожки могут накладываться.
    Stay,
}

impl Project {
    /// Меняет скорость и сдвигает то, что стоит на дорожке правее. Пары сдвинутых клипов едут
    /// вместе с ними. Как и другие многошаговые правки, вызывается над копией документа.
    pub fn retime_clip(
        &mut self,
        clip: ClipId,
        speed: Speed,
        gap: GapPolicy,
        links: LinkPolicy,
    ) -> Result<EditOutcome, ClipOpError> {
        self.change_length(clip, gap, links, |project| {
            project.set_clip_speed(clip, speed)
        })
    }

    /// Меняет длину клипа правкой `resize` и сдвигает соседей вслед за его концом.
    pub(super) fn change_length(
        &mut self,
        clip: ClipId,
        gap: GapPolicy,
        links: LinkPolicy,
        resize: impl FnOnce(&mut Self) -> Result<EditOutcome, ClipOpError>,
    ) -> Result<EditOutcome, ClipOpError> {
        let track = self.editable_track_of(clip)?;
        let end = |project: &Self| project.clip(clip).map(Clip::end);
        let old_end = end(self).ok_or(ClipOpError::ClipNotFound)?;
        let transitions = self.transitions.clone();
        if resize(self)? == EditOutcome::Unchanged {
            return Ok(EditOutcome::Unchanged);
        }
        let new_end = end(self).ok_or(ClipOpError::ClipNotFound)?;
        let mut shifts = self.neighbor_shifts(track, gap, clip, old_end, new_end);
        if links == LinkPolicy::PreserveLinks {
            for (moved, shift) in shifts.clone() {
                for partner in self.linked_partners(moved) {
                    shifts.entry(partner).or_insert(shift);
                }
            }
        }
        self.shift_clips(&shifts)?;
        self.revive_transitions(transitions);
        Ok(EditOutcome::Changed)
    }

    fn neighbor_shifts(
        &self,
        track: TrackId,
        gap: GapPolicy,
        clip: ClipId,
        old_end: Time,
        new_end: Time,
    ) -> HashMap<ClipId, i64> {
        let later = self
            .track(track)
            .into_iter()
            .flat_map(|track| track.clips())
            .filter(|other| other.id() != clip && other.start() >= old_end);
        match self.neighbors_of(track, gap) {
            Neighbors::Stay => HashMap::new(),
            Neighbors::Follow => {
                let shift = new_end.ticks() - old_end.ticks();
                later.map(|other| (other.id(), shift)).collect()
            }
            Neighbors::GiveWay => {
                let mut shifts = HashMap::new();
                let mut occupied_until = new_end.ticks();
                for other in later {
                    let shift = occupied_until - other.start().ticks();
                    // Дальше уже свободно: до остальных клип не достал.
                    if shift <= 0 {
                        break;
                    }
                    shifts.insert(other.id(), shift);
                    occupied_until = other.end().ticks() + shift;
                }
                shifts
            }
        }
    }

    fn neighbors_of(&self, track: TrackId, gap: GapPolicy) -> Neighbors {
        let closes_gaps = match gap {
            GapPolicy::Keep => false,
            GapPolicy::CloseOnMainTrack => self.is_main_track(track),
            GapPolicy::Close => true,
        };
        let is_sound = self
            .track(track)
            .is_some_and(|track| track.kind() == TrackKind::Audio);
        match (closes_gaps, is_sound) {
            (true, _) => Neighbors::Follow,
            (false, true) => Neighbors::Stay,
            (false, false) => Neighbors::GiveWay,
        }
    }
}
