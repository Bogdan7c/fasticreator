//! Разворачивание: содержимое составного клипа возвращается на дорожки того монтажа, где он лежал.
//!
//! Картинка и звук разворачиваются каждый от своей дорожки и показывают ровно то время, которое
//! было видно. Сам составной клип остаётся в библиотеке: его могут показывать другие клипы.

use super::renumber::CopiedLinks;
use super::seats::{Growth, Newcomers, Presence, suits_main_track};
use super::{Montage, Project, SequenceId, Track};
use crate::model::band::CopiedMusic;
use crate::model::ids::{ClipId, TrackId};
use crate::model::knowledge::Knowledge;
use crate::model::media::MediaKind;
use crate::model::project::{Clip, ClipEdge, ClipMotion, ClipOpError, LinkPolicy, TrackKind};
use crate::model::time::{Time, TimeRange};
use std::collections::HashMap;

/// Что было назначено самому составному клипу и потому на его содержимое не переходит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostOnUnfold {
    Effects,
    Masks,
    Pins,
    Copies,
    Physics,
    /// Положение, размер, прозрачность, обрезка, наложение, громкость.
    Look,
    Animation,
    Fades,
    /// Громкость внутри и снаружи вместе выше предела шкалы.
    Loudness,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfoldedClips {
    pub clips: Vec<ClipId>,
    pub lost: Vec<LostOnUnfold>,
}

impl Project {
    /// Разворачивает все составные клипы из названных. Вызывается над копией документа.
    pub(crate) fn unfold_compounds(
        &mut self,
        clips: &[ClipId],
        links: LinkPolicy,
        knowledge: &Knowledge,
    ) -> Result<UnfoldedClips, ClipOpError> {
        let mut halves = self.with_partners(clips, links);
        halves.retain(|clip| self.compound_of(*clip).is_ok());
        if halves.is_empty() {
            return Err(ClipOpError::CompoundExpected);
        }
        for half in &halves {
            self.editable_track_of(*half)?;
        }
        let mut unfolded = UnfoldedClips {
            clips: Vec::new(),
            lost: Vec::new(),
        };
        // Пары известны только до разворачивания: первая половина исчезает раньше второй.
        let instances: Vec<(ClipId, ClipId)> = halves
            .into_iter()
            .map(|half| (half, self.instance_of(half)))
            .collect();
        // Связь внутри одного экземпляра общая у картинки и звука, а у разных копий своя.
        let mut copied_links: HashMap<ClipId, CopiedLinks> = HashMap::new();
        for (half, instance) in instances {
            let too_loud = self
                .is_too_loud_unfolded(half)
                .then_some(LostOnUnfold::Loudness);
            let settings = self.clip(half).into_iter().flat_map(own_settings);
            for lost in settings.chain(too_loud) {
                if !unfolded.lost.contains(&lost) {
                    unfolded.lost.push(lost);
                }
            }
            unfolded.clips.extend(self.unfold_half(
                half,
                copied_links.entry(instance).or_default(),
                knowledge,
            )?);
        }
        self.drop_lonely_links(&unfolded.clips);
        Ok(unfolded)
    }

    /// Не хватит ли одной дорожке шкалы на громкость двух: своей и той, где лежал клип.
    fn is_too_loud_unfolded(&self, half: ClipId) -> bool {
        let mut tracks = self.tracks().iter();
        let holder = tracks.find(|track| track.clip(half).is_some());
        let inside = self.compound_of(half).ok();
        let inside = inside.and_then(|compound| self.montage(SequenceId::Compound(compound)));
        holder.zip(inside).is_some_and(|(holder, inside)| {
            holder.kind == TrackKind::Audio
                && inside
                    .tracks()
                    .iter()
                    .any(|track| track.mix.is_too_loud_through(holder.mix))
        })
    }

    /// Один адрес на картинку и звук, стоящие друг под другом.
    fn instance_of(&self, half: ClipId) -> ClipId {
        let span = |clip: ClipId| self.clip(clip).map(Clip::timeline);
        let halves = self.compound_halves(half).unwrap_or_default();
        let together = halves
            .into_iter()
            .filter(|other| span(*other) == span(half));
        together.min().unwrap_or(half)
    }

    /// Разворачивает одну картинку или один звук.
    fn unfold_half(
        &mut self,
        half: ClipId,
        links: &mut CopiedLinks,
        knowledge: &Knowledge,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let compound = self.compound_of(half)?;
        let outer = self.clip(half).ok_or(ClipOpError::ClipNotFound)?.clone();
        if !outer.speed().is_normal() || outer.motion() != ClipMotion::Forward {
            return Err(ClipOpError::CompoundRetimed);
        }
        let mut contents = self.shown_part(SequenceId::Compound(compound), &outer, knowledge)?;
        contents.renumber(&mut self.ids, links);
        let source = self.band.clone();
        let copies = contents
            .tracks
            .iter_mut()
            .flat_map(|track| &mut track.clips);
        self.give_own_music(copies, &source, &mut CopiedMusic::default());
        let parts = contents
            .tracks
            .iter_mut()
            .flat_map(|track| &mut track.clips);
        self.grow_parts_of(compound, parts);
        let home = self.editable_track_of(half)?;
        let transitions = self.remembered_transitions();
        self.delete_clip(half, knowledge)?;
        let placed = self.seat_contents(contents, &outer, home)?;
        self.replace_mattes(&[half], &placed);
        for clip in &placed {
            // У детали может быть своя маска, а двух сразу не бывает.
            if let Some(matte) = &outer.matte
                && self
                    .clip(*clip)
                    .is_some_and(|clip| clip.has_picture() && clip.matte().is_none())
            {
                self.set_clip_matte(*clip, Some(matte.clone()))?;
            }
        }
        self.hand_over_transitions(&transitions, &[half], &placed);
        Ok(placed)
    }

    fn is_graphic_sequence(&self, sequence: SequenceId) -> bool {
        matches!(sequence, SequenceId::Compound(compound) if self.is_graphic(compound))
    }

    /// Содержимое, которое было видно или слышно в клипе `outer`, уже на его месте.
    pub(super) fn shown_part(
        &self,
        sequence: SequenceId,
        outer: &Clip,
        knowledge: &Knowledge,
    ) -> Result<Montage, ClipOpError> {
        let from = outer.source_start();
        let until = outer.source_range().end();
        let mut inner = self
            .opened_at(sequence)
            .map_err(|_| ClipOpError::CompoundNotFound)?;
        // Детали остаются такими, какими их показывала эта копия.
        if let (SequenceId::Compound(compound), Some(outside)) = (sequence, outer.outside()) {
            inner.dress(compound, &outside.changes_at(Time::ZERO));
            if let Some(length) = outer.content_length() {
                inner.refit(compound, length);
            }
        }
        // Замок бережёт содержимое составного клипа, а здесь режется его копия.
        inner
            .tracks_mut()
            .iter_mut()
            .for_each(|track| track.locked = false);
        let spans: Vec<(ClipId, TimeRange)> = inner
            .tracks()
            .iter()
            .flat_map(Track::clips)
            .map(|clip| (clip.id(), clip.timeline()))
            .collect();
        // В конце графики стоит её последний кадр: детали, которые в нём видны, стоят до конца клипа.
        let end = spans.iter().map(|(_, span)| span.end()).max();
        if self.is_graphic_sequence(sequence) && end.is_some_and(|end| end < until) {
            for (clip, _) in spans.iter().filter(|(_, span)| Some(span.end()) == end) {
                inner.trim_clip(*clip, ClipEdge::End, until)?;
            }
        }
        for (clip, span) in spans {
            let hidden = span.end() <= from || until <= span.start();
            if hidden || inner.keep_between(clip, from, until).is_err() {
                // Кусок короче кадра отрезать нельзя, но и увидеть его нельзя.
                inner.delete_clip(clip, knowledge)?;
            }
        }
        let is_sound = outer.stream() == MediaKind::Audio;
        inner
            .tracks_mut()
            .retain(|track| (track.kind == TrackKind::Audio) == is_sound);
        // Соло внутри касалось только соседей внутри: снаружи его роль играет выключенный звук.
        let silenced: Vec<bool> = inner
            .tracks()
            .iter()
            .map(|track| !track.muted && inner.is_silenced(track, inner.tracks()))
            .collect();
        for (track, silenced) in inner.tracks_mut().iter_mut().zip(silenced) {
            track.mix.solo = false;
            if !silenced {
                continue;
            }
            // Слои эффектов соло не выключает, поэтому рядом с ними молчат сами клипы.
            if track.clips.iter().any(Clip::is_adjustment) {
                let sounding = track.clips.iter_mut().filter(|clip| !clip.is_adjustment());
                sounding.for_each(|clip| clip.enabled = false);
            } else {
                track.muted = true;
            }
        }
        let shift = outer.start().ticks() - from.ticks();
        for track in inner.tracks_mut() {
            track.clips = std::mem::take(&mut track.clips)
                .into_iter()
                .map(|clip| clip.shifted_by(shift))
                .collect();
            for clip in &mut track.clips {
                clip.enabled = clip.enabled && outer.enabled;
            }
        }
        let mut shown = inner.montage.into_own();
        shown.markers = Default::default();
        Ok(shown)
    }

    fn keep_between(&mut self, clip: ClipId, from: Time, until: Time) -> Result<(), ClipOpError> {
        let span = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?.timeline();
        if span.start() < from {
            self.trim_clip(clip, ClipEdge::Start, from)?;
        }
        if until < span.end() {
            self.trim_clip(clip, ClipEdge::End, until)?;
        }
        Ok(())
    }

    /// Расставляет дорожки содержимого, начиная с той, где лежал составной клип.
    fn seat_contents(
        &mut self,
        contents: Montage,
        outer: &Clip,
        home: TrackId,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let home_presence = self
            .track(home)
            .map(Presence::of)
            .ok_or(ClipOpError::TrackNotFound)?;
        let mut tracks = contents.tracks;
        tracks.retain(|track| !track.clips.is_empty());
        let growth = match outer.stream() {
            MediaKind::Video => {
                tracks.reverse();
                Growth::Up
            }
            MediaKind::Audio => Growth::Down,
        };
        let mut placed = Vec::new();
        let mut last = None;
        for track in tracks {
            let newcomers = Newcomers {
                kind: track.kind,
                presence: Presence::of(&track).under(&home_presence),
                span: outer.timeline(),
                only_layers: track.clips.iter().all(Clip::is_adjustment),
                suits_main_track: suits_main_track(&track.clips),
            };
            let at_home = last.is_none()
                && self
                    .track(home)
                    .is_some_and(|home| self.seats(home, &newcomers));
            let seat = if at_home {
                home
            } else {
                self.seat_beside(last.unwrap_or(home), growth, &newcomers)?
            };
            last = Some(seat);
            for clip in track.clips.iter().cloned() {
                placed.push(self.insert_prepared_clip(seat, clip)?);
            }
        }
        self.transitions_mut()
            .extend(contents.transitions.into_own());
        self.remove_invalid_transitions();
        Ok(placed)
    }

    /// Связь, в которой остался один клип, больше ничего не связывает.
    fn drop_lonely_links(&mut self, clips: &[ClipId]) {
        for clip in clips {
            if self.linked_partners(*clip).is_empty()
                && let Ok(clip) = self.editable_clip_mut(*clip)
            {
                clip.set_link(None);
            }
        }
    }
}

/// Всё, что настроено у самого составного клипа.
pub(super) fn own_settings(clip: &Clip) -> impl Iterator<Item = LostOnUnfold> {
    let plain = crate::model::clip_style::ClipStyle::default();
    let settings = [
        (!clip.effects.instances().is_empty(), LostOnUnfold::Effects),
        (!clip.masks.masks().is_empty(), LostOnUnfold::Masks),
        (!clip.pins.is_empty(), LostOnUnfold::Pins),
        (clip.copies.is_some(), LostOnUnfold::Copies),
        (clip.physics.is_some(), LostOnUnfold::Physics),
        (
            clip.style != plain || !clip.repaint.is_empty(),
            LostOnUnfold::Look,
        ),
        (
            clip.keyframes != Default::default()
                || !clip.motions.is_empty()
                || clip.outside.moves(),
            LostOnUnfold::Animation,
        ),
        (clip.fades != Default::default(), LostOnUnfold::Fades),
    ];
    settings
        .into_iter()
        .filter_map(|(is_set, setting)| is_set.then_some(setting))
}
