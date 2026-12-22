//! Сворачивание: выбранные клипы переезжают в новый составной клип, а на их месте встаёт он.
//!
//! Картинка и звук готового монтажа от этого не меняются. Поэтому составной клип ложится на
//! главную дорожку, только если между выбранными клипами на ней не остаётся чужих: иначе он
//! встаёт прямо над ней, и чужие клипы видны сквозь его пустоты.

use super::seats::{Growth, Newcomers, Presence, suits_main_track};
use super::{Montage, Project, Track};
use crate::model::creative::Transition;
use crate::model::ids::{ClipId, CompoundId, TrackId};
use crate::model::media::MediaKind;
use crate::model::project::{
    Clip, ClipContent, ClipOpError, ClipSpec, LinkPolicy, MediaPlace, Speed, TrackKind,
    track_cleanup::automatic_name,
};
use crate::model::time::{Time, TimeRange};

/// Что появилось вместо выбранных клипов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoldedClips {
    pub compound: CompoundId,
    /// Картинка и её звук; чего внутри нет, того нет и здесь.
    pub clips: Vec<ClipId>,
}

impl Project {
    /// Собирает клипы в составной клип. Вызывается над копией документа.
    pub fn fold_into_compound(
        &mut self,
        clips: &[ClipId],
        links: LinkPolicy,
    ) -> Result<FoldedClips, ClipOpError> {
        let chosen = self.with_partners(clips, links);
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
        let lowest_picture = self.lowest_track_with(&chosen, TrackKind::Video);
        let transitions = self.transitions.clone();

        let montage = self.lift_out(&chosen, span.start());
        let name = self.next_compound_name();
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
        };
        let mut folded = Vec::new();
        if streams.video {
            let track = self.picture_seat(lowest_picture, span)?;
            folded.push(self.add_clip(track, spec(MediaKind::Video))?);
        }
        if streams.audio {
            let track = self.sound_seat(span);
            folded.push(self.add_clip(track, spec(MediaKind::Audio))?);
        }
        if folded.len() > 1 {
            self.link_clips(&folded)?;
        }
        self.hand_over_transitions(transitions, &chosen, &folded);
        Ok(FoldedClips {
            compound,
            clips: folded,
        })
    }

    fn lowest_track_with(&self, clips: &[ClipId], kind: TrackKind) -> Option<TrackId> {
        self.tracks
            .iter()
            .rev()
            .filter(|track| track.kind == kind)
            .find(|track| track.clips.iter().any(|clip| clips.contains(&clip.id)))
            .map(Track::id)
    }

    /// Вынимает клипы вместе с порядком дорожек и переходами между ними. Начало — в `origin`.
    fn lift_out(&mut self, chosen: &[ClipId], origin: Time) -> Montage {
        let mut montage = Montage::default();
        for track in &mut self.tracks {
            let (taken, left): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut track.clips)
                .into_iter()
                .partition(|clip| chosen.contains(&clip.id));
            track.clips = left;
            track.invalidate_clip_intervals();
            if taken.is_empty() {
                continue;
            }
            let mut inner = Track::new(self.ids.track(), track.kind, &track.name);
            inner.visible = track.visible;
            inner.muted = track.muted;
            for clip in taken {
                inner.insert_clip(clip.shifted_by(-origin.ticks()));
            }
            montage.tracks.push(inner);
        }
        let (inside, outside): (Vec<_>, Vec<_>) = std::mem::take(&mut self.transitions)
            .into_iter()
            .partition(|transition| {
                chosen.contains(&transition.outgoing()) && chosen.contains(&transition.incoming())
            });
        montage.transitions = inside;
        self.transitions = outside;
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

    /// Дорожка для картинки: своя, если на ней свободно, иначе прямо над ней. Одни титры
    /// видеодорожки не имеют и встают поверх всего.
    fn picture_seat(
        &mut self,
        own: Option<TrackId>,
        span: TimeRange,
    ) -> Result<TrackId, ClipOpError> {
        let newcomers = Newcomers::one_clip(TrackKind::Video, span);
        let Some(own) = own else {
            return match self.free_place(TrackKind::Video, span) {
                MediaPlace::Track(track) => Ok(track),
                MediaPlace::NewTrack(place) => self.add_track_at(TrackKind::Video, place),
            };
        };
        match self.track(own) {
            Some(track) if self.seats(track, &newcomers) => Ok(own),
            _ => self.seat_beside(own, Growth::Up, &newcomers),
        }
    }

    /// Первая слышная звуковая дорожка, где на это время свободно, а если такой нет — новая.
    pub(super) fn sound_seat(&mut self, span: TimeRange) -> TrackId {
        let newcomers = Newcomers::one_clip(TrackKind::Audio, span);
        let free = self
            .tracks
            .iter()
            .find(|track| self.seats(track, &newcomers))
            .map(Track::id);
        free.unwrap_or_else(|| self.add_seat(self.tracks.len(), TrackKind::Audio, Presence::NORMAL))
    }

    /// Переходы между ушедшим и оставшимся клипом достаются тому, кто встал на место ушедшего.
    pub(super) fn hand_over_transitions(
        &mut self,
        before: Vec<Transition>,
        gone: &[ClipId],
        replacements: &[ClipId],
    ) {
        let candidates = |clip: ClipId| match gone.contains(&clip) {
            true => replacements.to_vec(),
            false => vec![clip],
        };
        let mut handed = Vec::new();
        for transition in before {
            let ends = [transition.outgoing(), transition.incoming()];
            if !ends.iter().any(|end| gone.contains(end)) {
                continue;
            }
            let pairs = candidates(ends[0]).into_iter().flat_map(|left| {
                candidates(ends[1])
                    .into_iter()
                    .map(move |right| (left, right))
            });
            let fits = |(left, right): &(ClipId, ClipId)| {
                self.validate_transition_for_restore(*left, *right, transition.duration())
                    .is_ok()
            };
            // Переход внутри ушедшего ушёл вместе с ним: оба его конца заменять нельзя.
            let moved_inside = ends.iter().all(|end| gone.contains(end));
            if let Some((left, right)) = pairs.into_iter().find(fits).filter(|_| !moved_inside) {
                handed.push(Transition::new(
                    transition.id(),
                    left,
                    right,
                    transition.duration(),
                    transition.kind().clone(),
                ));
            }
        }
        self.revive_transitions(handed);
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
    pub(super) fn shifted_by(mut self, ticks: i64) -> Self {
        let moved = |time: Time| Time::from_ticks(time.ticks().saturating_add(ticks));
        self.timeline = TimeRange::assume(moved(self.start()), moved(self.end()));
        self
    }
}
