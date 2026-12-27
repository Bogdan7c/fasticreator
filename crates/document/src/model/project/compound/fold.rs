//! Сворачивание: выбранные клипы переезжают в новый составной клип, а на их месте встаёт он.
//!
//! Картинка и звук готового монтажа от этого не меняются, а где это невозможно, об этом говорит
//! [`FoldedPicture`]. Составной клип ложится на
//! главную дорожку, только если между выбранными клипами на ней не остаётся чужих: иначе он
//! встаёт прямо над ней, и чужие клипы видны сквозь его пустоты.

use super::seats::{Growth, Newcomers, Presence, suits_main_track};
use super::stacking::FoldedPicture;
use super::{Montage, Project, Track};
use crate::model::creative::{Joint, Transition};
use crate::model::ids::{ClipId, CompoundId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::media::MediaKind;
use crate::model::project::{
    Clip, ClipContent, ClipOpError, ClipSpec, LinkPolicy, MediaPlace, Speed, TrackKind,
    track_cleanup::automatic_name,
};
use crate::model::sound_care::Ducking;
use crate::model::time::{Time, TimeRange};

/// Что появилось вместо выбранных клипов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedClips {
    pub compound: CompoundId,
    /// Картинка и её звук; чего внутри нет, того нет и здесь.
    pub clips: Vec<ClipId>,
    pub picture: FoldedPicture,
}

impl Project {
    /// Собирает клипы в составной клип. Вызывается над копией документа.
    pub(crate) fn fold_into_compound(
        &mut self,
        clips: &[ClipId],
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<FoldedClips, ClipOpError> {
        // Маска уходит внутрь вместе с тем, что она вырезает: снаружи её было бы не достать.
        let chosen = self.with_partners(&self.with_mattes(clips), links);
        for clip in &chosen {
            self.editable_track_of(*clip)?;
        }
        let members = || chosen.iter().filter_map(|id| self.clip(*id));
        if members().all(Clip::is_adjustment) {
            return Err(ClipOpError::NothingBeneathLayer);
        }
        let start = members().map(Clip::start).min();
        let end = members().map(Clip::end).max();
        let span = start
            .zip(end)
            .and_then(|(start, end)| TimeRange::new(start, end).ok())
            .ok_or(ClipOpError::ClipNotFound)?;
        // Внутри соло значит то же, что и снаружи, но сам составной клип тоже должно быть слышно.
        // Уступать речи внутри одной музыки некому: она остаётся снаружи, туда же идёт и
        // приглушение.
        let ducking = self.shared_ducking(&chosen);
        let presence = Presence::NORMAL
            .with_solo(self.any_on_solo(&chosen))
            .with_ducking(ducking);
        let holds_graphic = self.are_drawn(members());
        if self.looks_with_own(&chosen) {
            return Err(ClipOpError::LooksDiffer);
        }
        let kind = if holds_graphic {
            TrackKind::Text
        } else {
            TrackKind::Video
        };
        let seat = self.picture_seat_for(&chosen, kind);
        let transitions = self.remembered_transitions();

        self.release_children_of(&chosen, knowledge);
        let mut montage = self.lift_out(&chosen, span.start());
        if ducking.is_on() {
            for track in &mut montage.tracks {
                track.mix.ducking = Ducking::OFF;
            }
        }
        let name = self.next_compound_name(holds_graphic);
        let compound = self.add_compound(name.clone(), montage);
        let streams = self
            .compound(compound)
            .ok_or(ClipOpError::CompoundNotFound)?
            .streams();

        let spec = |stream| ClipSpec {
            name: name.clone(),
            content: ClipContent::Compound(compound),
            text_presentation: None,
            stream,
            timeline: span,
            source_start: Time::ZERO,
            speed: Speed::NORMAL,
            motions: Vec::new(),
            style: None,
            physics: None,
        };
        let mut folded = Vec::new();
        if streams.video {
            let track = self.picture_seat(seat.beside, kind, span)?;
            folded.push(self.add_clip(track, spec(MediaKind::Video))?);
        }
        if streams.audio {
            let track = self.sound_seat(span, presence);
            folded.push(self.add_clip(track, spec(MediaKind::Audio))?);
        }
        if folded.len() > 1 {
            self.link_clips(&folded)?;
        }
        self.replace_mattes(&chosen, &folded);
        self.hand_over_transitions(&transitions, &chosen, &folded);
        Ok(FoldedClips {
            compound,
            clips: folded,
            picture: seat.picture,
        })
    }

    fn any_on_solo(&self, clips: &[ClipId]) -> bool {
        let mut on_solo = self.tracks().iter().filter(|track| track.mix.solo);
        on_solo.any(|track| clips.iter().any(|clip| track.clip(*clip).is_some()))
    }

    /// Приглушение, если под речь убавлены все выбранные звуки. Когда рядом сворачивают и то,
    /// что не убавлено, речь скорее всего среди него, и приглушение остаётся внутри.
    fn shared_ducking(&self, clips: &[ClipId]) -> Ducking {
        let sounding = self.tracks().iter().filter(|track| {
            let mut own = clips.iter().filter_map(|clip| track.clip(*clip));
            track.kind == TrackKind::Audio && own.any(|clip| !clip.is_adjustment())
        });
        let mut deepest = Ducking::OFF;
        for track in sounding {
            if !track.mix.ducking.is_on() {
                return Ducking::OFF;
            }
            deepest = deepest.max(track.mix.ducking);
        }
        deepest
    }

    /// Вынимает клипы вместе с порядком дорожек и переходами между ними. Начало — в `origin`.
    fn lift_out(&mut self, chosen: &[ClipId], origin: Time) -> Montage {
        let mut montage = Montage::default();
        for track in &mut self.montage.tracks {
            if !track.clips.iter().any(|clip| chosen.contains(&clip.id)) {
                continue;
            }
            let (taken, left): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut track.clips)
                .into_iter()
                .partition(|clip| chosen.contains(&clip.id));
            track.clips = left;
            track.invalidate_clip_intervals();
            let mut inner = Track::new(self.ids.track(), track.kind, &track.name);
            inner.visible = track.visible;
            inner.muted = track.muted;
            inner.mix = track.mix;
            inner.effects = track.effects.with_fresh_ids(&mut self.ids);
            for clip in taken {
                inner.insert_clip(clip.shifted_by(-origin.ticks()));
            }
            montage.tracks.push(inner);
        }
        let (inside, outside): (Vec<_>, Vec<_>) = std::mem::take(self.transitions_mut())
            .into_iter()
            .partition(|transition| {
                transition
                    .joint()
                    .clips()
                    .all(|clip| chosen.contains(&clip))
            });
        montage.transitions = inside.into();
        *self.transitions_mut() = outside;
        self.remove_invalid_transitions();
        self.give_main_track(&mut montage);
        name_tracks(&mut montage.tracks);
        montage
    }

    /// Нижняя видеодорожка внутри становится главной. Если на ней наложения или слои, под неё
    /// подкладывается пустая: главная дорожка их не допускает.
    fn give_main_track(&mut self, montage: &mut Montage) {
        let lowest = montage
            .tracks
            .iter()
            .rposition(|track| track.kind == TrackKind::Video);
        if lowest.is_some_and(|index| suits_main_track(&montage.tracks[index].clips)) {
            return;
        }
        let below_pictures = montage
            .tracks
            .iter()
            .rposition(|track| track.kind != TrackKind::Audio)
            .map_or(0, |index| index + 1);
        let main = Track::new(self.ids.track(), TrackKind::Video, "");
        montage.tracks.insert(below_pictures, main);
    }

    /// Дорожка для картинки: своя, если на ней свободно, иначе прямо над ней.
    fn picture_seat(
        &mut self,
        own: Option<TrackId>,
        kind: TrackKind,
        span: TimeRange,
    ) -> Result<TrackId, ClipOpError> {
        let newcomers = Newcomers::one_clip(kind, span);
        let Some(own) = own else {
            return match self.free_place(kind, span) {
                MediaPlace::Track(track) => Ok(track),
                MediaPlace::NewTrack(place) => self.add_track_at(kind, place),
            };
        };
        match self.track(own) {
            Some(track) if self.seats(track, &newcomers) => Ok(own),
            _ => self.seat_beside(own, Growth::Up, &newcomers),
        }
    }

    /// Первая слышная звуковая дорожка, где на это время свободно, а если такой нет — новая.
    pub(super) fn sound_seat(&mut self, span: TimeRange, presence: Presence) -> TrackId {
        let newcomers = Newcomers {
            presence,
            ..Newcomers::one_clip(TrackKind::Audio, span)
        };
        let free = self
            .tracks()
            .iter()
            .find(|track| self.seats(track, &newcomers))
            .map(Track::id);
        free.unwrap_or_else(|| {
            self.add_seat(self.tracks().len(), TrackKind::Audio, &newcomers.presence)
        })
    }

    /// Переходы между ушедшим и оставшимся клипом достаются тому, кто встал на место ушедшего.
    pub(super) fn hand_over_transitions(
        &mut self,
        before: &[Transition],
        gone: &[ClipId],
        replacements: &[ClipId],
    ) {
        let candidates = |clip: ClipId| match gone.contains(&clip) {
            true => replacements.to_vec(),
            false => vec![clip],
        };
        let mut handed = Vec::new();
        for transition in before {
            // Появление и уход принадлежат самому ушедшему клипу.
            let Joint::Cut { outgoing, incoming } = transition.joint() else {
                continue;
            };
            let ends = [outgoing, incoming];
            if !ends.iter().any(|end| gone.contains(end)) {
                continue;
            }
            let pairs = candidates(ends[0]).into_iter().flat_map(|left| {
                candidates(ends[1])
                    .into_iter()
                    .map(move |right| Joint::Cut {
                        outgoing: left,
                        incoming: right,
                    })
            });
            let fits = |joint: &Joint| self.has_room_for(*joint, transition.duration());
            // Переход внутри ушедшего ушёл вместе с ним: оба его конца заменять нельзя.
            let moved_inside = ends.iter().all(|end| gone.contains(end));
            if let Some(joint) = pairs.into_iter().find(fits).filter(|_| !moved_inside) {
                handed.push(Transition::new(
                    transition.id(),
                    joint,
                    transition.duration(),
                    transition.kind().clone(),
                ));
            }
        }
        self.revive_transitions(&handed);
    }
}

/// Имена по порядку: видео и титры считаются снизу, звук — сверху.
fn name_tracks(tracks: &mut [Track]) {
    for kind in [TrackKind::Video, TrackKind::Text, TrackKind::Audio] {
        let mut same: Vec<&mut Track> = tracks
            .iter_mut()
            .filter(|track| track.kind == kind)
            .collect();
        if kind != TrackKind::Audio {
            same.reverse();
        }
        for (number, track) in (1..).zip(same) {
            track.name = automatic_name(kind, number);
        }
    }
}

impl Clip {
    /// Тот же клип в другом месте монтажа.
    pub(in crate::model::project) fn shifted_by(mut self, ticks: i64) -> Self {
        let moved = |time: Time| Time::from_ticks(time.ticks().saturating_add(ticks));
        self.timeline = TimeRange::assume(moved(self.start()), moved(self.end()));
        self
    }
}
