//! Скорость клипа вместе с соседями: ускорение не оставляет дыру, замедление никого не накрывает.

use super::editing::on_frame_grid;
use super::{Clip, ClipOpError, EditOutcome, GapPolicy, LinkPolicy, Project, TrackKind};
use crate::model::ids::{ClipId, TrackId};
use crate::model::media::MediaKind;
use crate::model::speed_curve::{SpeedCurve, SpeedRendering};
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

/// Новый ход одного клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipPace {
    pub clip: ClipId,
    pub speed: SpeedCurve,
}

/// Звук, который меняет скорость вместе со своей картинкой.
struct Follower {
    sound: ClipId,
    picture: ClipId,
    /// Момент материала, по которому их сверяют: с него начинается картинка.
    moment: Time,
    /// На сколько тиков монтажа звук показывает этот момент позже картинки.
    late_by: i64,
}

impl Project {
    /// Меняет скорость клипов и сдвигает то, что стоит на дорожке правее. Пары сдвинутых клипов
    /// едут вместе с ними. Как и другие многошаговые правки, вызывается над копией документа.
    ///
    /// Все клипы одной правки передаются сразу: картинка и звук меняют длину по очереди, и
    /// посередине пара разошлась бы, а переход на её стыке пропал.
    pub(crate) fn retime_clips(
        &mut self,
        paces: Vec<ClipPace>,
        gap: GapPolicy,
        links: LinkPolicy,
    ) -> Result<EditOutcome, ClipOpError> {
        let transitions = self.remembered_transitions();
        let followers = if links.keeps_partners() {
            self.followers(&paces)
        } else {
            Vec::new()
        };
        let mut outcome = EditOutcome::Unchanged;
        for ClipPace { clip, speed } in paces {
            let resize = |project: &mut Self| project.set_clip_speed(clip, speed);
            if self.change_length(clip, gap, links, resize)? == EditOutcome::Changed {
                outcome = EditOutcome::Changed;
            }
        }
        self.catch_up(&followers)?;
        self.revive_transitions(&transitions);
        Ok(outcome)
    }

    fn followers(&self, paces: &[ClipPace]) -> Vec<Follower> {
        let follower = |pace: &ClipPace| {
            let sound = self.clip(pace.clip)?;
            let picture = self.picture_of(sound)?;
            // Новый ход у них разный: вместе они больше не идут.
            paces
                .iter()
                .find(|other| other.clip == picture.id() && other.speed == pace.speed)?;
            let moment = picture.source_time_at(picture.start());
            Some(Follower {
                sound: sound.id(),
                picture: picture.id(),
                moment,
                late_by: lateness(sound, picture, moment),
            })
        };
        paces.iter().filter_map(follower).collect()
    }

    /// Картинка, с которой связанный звук идёт шаг в шаг.
    pub fn picture_of(&self, sound: &Clip) -> Option<&Clip> {
        if sound.stream() != MediaKind::Audio {
            return None;
        }
        self.linked_partners(sound.id())
            .into_iter()
            .filter_map(|id| self.clip(id))
            .find(|clip| clip.stream() == MediaKind::Video && clip.shares_pace_with(sound))
    }

    /// Возвращает звук к его картинке. Если он начинался раньше неё, его начало на новой скорости
    /// заняло другое время, и без сдвига слова ушли бы от губ.
    fn catch_up(&mut self, followers: &[Follower]) -> Result<(), ClipOpError> {
        let frame = self.settings.frame_rate().frame_duration();
        let mut shifts = HashMap::new();
        for follower in followers {
            let clip = |id| self.clip(id).ok_or(ClipOpError::ClipNotFound);
            let (sound, picture) = (clip(follower.sound)?, clip(follower.picture)?);
            let drift = lateness(sound, picture, follower.moment) - follower.late_by;
            // Один-два тика — округление самого пересчёта.
            if drift.abs() > 2 {
                let start = Time::from_ticks(sound.start().ticks() - drift);
                let start = on_frame_grid(start, frame);
                shifts.insert(sound.id(), start.ticks() - sound.start().ticks());
            }
        }
        self.shift_clips(&shifts)
    }

    /// Меняет, как показывать и озвучивать необычную скорость. Длина клипа остаётся прежней.
    pub(crate) fn set_clip_speed_rendering(
        &mut self,
        clip: ClipId,
        rendering: SpeedRendering,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        if clip.speed_rendering == rendering {
            return Ok(EditOutcome::Unchanged);
        }
        clip.speed_rendering = rendering;
        Ok(EditOutcome::Changed)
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
        let transitions = self.remembered_transitions();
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
        self.revive_transitions(&transitions);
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

/// На сколько тиков монтажа `sound` показывает `moment` материала позже, чем `picture`.
fn lateness(sound: &Clip, picture: &Clip, moment: Time) -> i64 {
    sound.timeline_time_of(moment).ticks() - picture.timeline_time_of(moment).ticks()
}

#[cfg(test)]
#[path = "retime_tests.rs"]
mod tests;
