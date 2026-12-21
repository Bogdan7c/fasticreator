//! Ход клипа по материалу: вперёд, назад или стоп-кадр. Вся связь времени монтажа с временем
//! исходника считается здесь, поэтому обрезка, разрез и движок не могут понимать её по-разному.

use super::{Clip, ClipOpError, EditOutcome, LinkPolicy, Project};
use crate::model::effects::EffectTarget;
use crate::model::ids::ClipId;
use crate::model::keyframe::ClipKeyframes;
use crate::model::time::{Time, TimeRange, TimeSpan};
use std::collections::HashMap;

/// Как клип проходит по своему материалу.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClipMotion {
    #[default]
    Forward,
    Reverse,
    /// Один и тот же кадр всю длину клипа: материал не расходуется, звука нет.
    Hold,
}

impl Clip {
    pub const fn motion(&self) -> ClipMotion {
        self.motion
    }

    /// Материал, который занимает клип. У стоп-кадра он пуст: это точка.
    pub fn source_range(&self) -> TimeSpan {
        TimeSpan::new(self.source_start, self.source_end())
    }

    fn source_end(&self) -> Time {
        plus(self.source_start, self.consumed(self.duration()))
    }

    /// Момент материала, который виден в момент монтажа `at`.
    pub fn source_time_at(&self, at: Time) -> Time {
        match self.motion {
            ClipMotion::Forward => plus(
                self.source_start,
                self.consumed(minus(at, self.timeline.start())),
            ),
            ClipMotion::Reverse => plus(
                self.source_start,
                self.consumed(minus(self.timeline.end(), at)),
            ),
            ClipMotion::Hold => self.source_start,
        }
    }

    /// Начало материала для куска клипа, который займёт на монтаже `piece`.
    /// Кусок может выходить за края клипа: так считается растягивание.
    pub(super) fn source_start_of(&self, piece: TimeRange) -> Time {
        match self.motion {
            // Назад клип идёт с конца материала, поэтому его начало стоит на правом краю.
            ClipMotion::Reverse => self.source_time_at(piece.end()),
            ClipMotion::Forward | ClipMotion::Hold => self.source_time_at(piece.start()),
        }
    }

    /// Сколько материала уходит на отрезок монтажа.
    pub(super) fn consumed(&self, timeline: Time) -> Time {
        match self.motion {
            ClipMotion::Forward | ClipMotion::Reverse => {
                timeline.multiplied_saturating(self.speed.ratio())
            }
            ClipMotion::Hold => Time::ZERO,
        }
    }
}

impl Project {
    /// Разворачивает клипы. Стоп-кадр и текст хода не имеют и остаются как есть.
    pub fn set_clips_reversed(
        &mut self,
        clips: &[ClipId],
        reversed: bool,
        links: LinkPolicy,
    ) -> Result<EditOutcome, ClipOpError> {
        let motion = if reversed {
            ClipMotion::Reverse
        } else {
            ClipMotion::Forward
        };
        let mut outcome = EditOutcome::Unchanged;
        for id in self.with_partners(clips, links) {
            let clip = self.editable_clip_mut(id)?;
            let turns = clip.media_source().is_some() && clip.motion != ClipMotion::Hold;
            if turns && clip.motion != motion {
                clip.motion = motion;
                outcome = EditOutcome::Changed;
            }
        }
        Ok(outcome)
    }

    /// Вставляет стоп-кадр картинки `clip` в точке `at` и раздвигает монтаж на его длину.
    /// Отдаёт номер вставленного клипа.
    pub fn freeze_frame(
        &mut self,
        clip: ClipId,
        at: Time,
        duration: Time,
        links: LinkPolicy,
    ) -> Result<ClipId, ClipOpError> {
        let track = self.editable_track_of(clip)?;
        let original = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if !original.accepts_effects_on(EffectTarget::Picture) || original.media_source().is_none()
        {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        if !original.timeline().contains(at) {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        let local = minus(at, original.start());
        let mut frozen = original.clone();
        frozen.source_start = original.source_time_at(at);
        frozen.motion = ClipMotion::Hold;
        frozen.timeline =
            TimeRange::new(at, plus(at, duration)).map_err(|_| ClipOpError::TimelineOutOfRange)?;
        frozen.style = original.keyframes.evaluate_style(&original.style, local);
        frozen.keyframes = ClipKeyframes::default();
        frozen.fades = Default::default();
        frozen.link = None;
        frozen.id = self.ids.clip();
        frozen.effects = frozen.effects.with_fresh_ids(&mut self.ids);

        let transitions = self.transitions.clone();
        if at > self.clip(clip).ok_or(ClipOpError::ClipNotFound)?.start() {
            self.split_clips(&[clip], at, links)?;
        }
        let mut shifts: HashMap<ClipId, i64> = self
            .track(track)
            .ok_or(ClipOpError::TrackNotFound)?
            .clips()
            .iter()
            .filter(|clip| clip.start() >= at)
            .map(|clip| (clip.id(), duration.ticks()))
            .collect();
        if links == LinkPolicy::PreserveLinks {
            for clip in shifts.keys().copied().collect::<Vec<_>>() {
                for partner in self.linked_partners(clip) {
                    shifts.insert(partner, duration.ticks());
                }
            }
        }
        self.shift_clips(&shifts)?;
        let id = frozen.id;
        let track = self
            .tracks
            .iter_mut()
            .find(|existing| existing.id == track)
            .ok_or(ClipOpError::TrackNotFound)?;
        track.insert_clip(frozen);
        self.revive_transitions(transitions);
        Ok(id)
    }
}

fn plus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_add(right.ticks()))
}

fn minus(left: Time, right: Time) -> Time {
    Time::from_ticks(left.ticks().saturating_sub(right.ticks()))
}

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;
