//! Клипы следуют за содержимым составного клипа, который они показывают.
//!
//! Клип, показанный целиком, принимает новую длину: иначе после правки внутри снаружи появился
//! бы чёрный хвост или пропал конец. Обрезанный руками клип остаётся каким был. Замки дорожек
//! этому не мешают: длина здесь следует из содержимого, а не из правки дорожки, и пара «картинка
//! и звук» обязана остаться одной длины.

use super::seats::Presence;
use super::{CompoundId, MontageView, Project, SequenceId, Track};
use crate::model::ids::{ClipId, TrackId};
use crate::model::media::MediaKind;
use crate::model::project::motion::MATERIAL_ROUNDING;
use crate::model::project::{
    Clip, ClipMotion, ClipOpError, EditOutcome, GapPolicy, LinkPolicy, MediaPlace, parts,
};
use crate::model::time::{Time, TimeRange};

/// Чем содержимое составного клипа отличается от того, что о нём записано.
struct ContentChange {
    compound: CompoundId,
    old_length: Time,
    new_length: Time,
    /// Звук или картинка, которых раньше внутри не было.
    appeared: Vec<MediaKind>,
}

impl Project {
    /// Приводит клипы всех монтажей в согласие с содержимым составных клипов.
    ///
    /// Вызывается после каждой правки. Изменение поднимается по вложенности: выросший клип
    /// удлиняет монтаж, в котором лежит, а тот — следующий.
    pub(crate) fn follow_compounds(&mut self) {
        let before = self.clone();
        // Вложенность конечна: составной клип не содержит сам себя, поэтому проходов не больше,
        // чем составных клипов.
        for _ in 0..=self.compounds.list.len() {
            let changes = self.content_changes();
            if changes.is_empty() {
                break;
            }
            for change in changes {
                self.apply_content_change(&change);
            }
        }
        // Длину и новые половины получила основа, а виды показывают те же клипы. В копии одного вида этого не делают:
        // до остальных правку донесёт тот, кто копию завёл.
        if !self.standing.is_one_look {
            self.pass_to_looks(&before);
        }
    }

    fn content_changes(&self) -> Vec<ContentChange> {
        let change = |compound: &super::Compound| {
            let montage = self.montage(SequenceId::Compound(compound.id))?;
            let duration = montage.duration();
            let new_length = if duration > Time::ZERO {
                duration
            } else {
                compound.length
            };
            let appeared = new_streams(compound, &montage);
            (new_length != compound.length || !appeared.is_empty()).then_some(ContentChange {
                compound: compound.id,
                old_length: compound.length,
                new_length,
                appeared,
            })
        };
        self.compounds.list.iter().filter_map(change).collect()
    }

    fn apply_content_change(&mut self, change: &ContentChange) {
        if let Some(entry) = self
            .compounds
            .list
            .iter_mut()
            .find(|entry| entry.id == change.compound)
        {
            entry.length = change.new_length;
            for stream in &change.appeared {
                match stream {
                    MediaKind::Video => entry.streams.video = true,
                    MediaKind::Audio => entry.streams.audio = true,
                }
            }
        }
        for sequence in self.sequences_showing(change.compound) {
            let followed = self.in_sequence(sequence, |project| {
                project.without_locks(|project| project.follow_content(change));
            });
            debug_assert!(followed.is_ok(), "монтаж найден перечислением полки");
        }
    }

    /// Правка, которую делает сама программа: замки стоят от руки человека.
    fn without_locks(&mut self, edit: impl FnOnce(&mut Self)) {
        let locked: Vec<TrackId> = self
            .tracks()
            .iter()
            .filter(|track| track.locked)
            .map(Track::id)
            .collect();
        if locked.is_empty() {
            edit(self);
            return;
        }
        for track in self.tracks_mut().iter_mut().filter(|track| track.locked) {
            track.locked = false;
        }
        edit(self);
        for track in self.tracks_mut() {
            if locked.contains(&track.id) {
                track.locked = true;
            }
        }
    }

    /// Правит клипы открытого монтажа вслед за содержимым составного клипа.
    fn follow_content(&mut self, change: &ContentChange) {
        let showing: Vec<ClipId> = self
            .tracks()
            .iter()
            .flat_map(Track::clips)
            .filter(|clip| clip.compound() == Some(change.compound))
            .map(Clip::id)
            .collect();
        if change.new_length != change.old_length {
            // Картинка и звук меняют длину по очереди, а соседи сдвигаются парами. Между двумя
            // шагами стык звука разошёлся, и судить о переходах можно только в конце.
            let transitions = self.remembered_transitions();
            for clip in &showing {
                self.follow_length(*clip, change);
            }
            self.revive_transitions(&transitions);
        }
        for stream in &change.appeared {
            for clip in &showing {
                self.add_missing_half(*clip, *stream);
            }
        }
    }

    fn follow_length(&mut self, id: ClipId, change: &ContentChange) {
        let Some(length) = self
            .clip(id)
            .filter(|clip| clip.shows_all_of(change.old_length))
            .map(|clip| clip.speed().length_between(Time::ZERO, change.new_length))
        else {
            return;
        };
        // Ускорение могло бы сжать содержимое до нуля, а пустых клипов не бывает.
        let length = length.max(self.settings.frame_rate().frame_duration());
        let resize = |project: &mut Self| project.set_shown_length(id, length);
        let before = self.clone();
        let moved = self.change_length(
            id,
            GapPolicy::CloseOnMainTrack,
            LinkPolicy::PreserveLinks,
            resize,
        );
        if moved.is_err() {
            // Соседям некуда подвинуться: пара одного из них упёрлась. Меняется только сам клип.
            *self = before;
            let resized = resize(self);
            debug_assert!(resized.is_ok(), "клип только что найден, замки сняты");
        }
    }

    fn set_shown_length(&mut self, id: ClipId, length: Time) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(id)?;
        let end = Time::from_ticks(clip.start().ticks().saturating_add(length.ticks()));
        let shrinks = length < clip.duration();
        clip.set_geometry(TimeRange::assume(clip.start(), end), Time::ZERO);
        if shrinks {
            clip.keep_animation(Time::ZERO, length);
        }
        if let Some(track) = self
            .tracks_mut()
            .iter_mut()
            .find(|track| track.clip(id).is_some())
        {
            track.reorder_after_clip_geometry_change();
        }
        self.remove_invalid_transitions();
        Ok(EditOutcome::Changed)
    }

    /// Ставит рядом с клипом его вторую половину: звук, который появился внутри, обязан быть
    /// слышен и снаружи.
    fn add_missing_half(&mut self, id: ClipId, stream: MediaKind) {
        let Some(present) = self.clip(id).cloned() else {
            return;
        };
        let has_half = self
            .compound_halves(id)
            .into_iter()
            .flatten()
            .filter_map(|half| self.clip(half))
            .any(|half| half.stream() == stream);
        if has_half {
            return;
        }
        let half = parts::Clip {
            id: self.ids.clip(),
            stream,
            style: Default::default(),
            keyframes: Default::default(),
            effects: Default::default(),
            masks: Default::default(),
            silhouette: Default::default(),
            fades: Default::default(),
            motions: Default::default(),
            // Всё, чем картинка гнётся, повторяется и держится за соседей, другой половине ни к чему: звук такого не хранит
            // вовсе, и файл вернул бы его другим.
            pins: Default::default(),
            copies: None,
            physics: None,
            repaint: Default::default(),
            follow: None,
            belonging: None,
            beside: None,
            matte: None,
            steadiness: None,
            blur: Default::default(),
            frames: Default::default(),
            link: None,
            ..parts::Clip::clone(&present)
        };
        let half = Clip::from(half);
        let new = half.id;
        let track = match stream {
            MediaKind::Audio => Ok(self.sound_seat(half.timeline(), Presence::NORMAL)),
            MediaKind::Video => self.seating_of(&half).and_then(|seating| {
                match self.free_place(seating.home(), half.timeline()) {
                    MediaPlace::Track(track) => Ok(track),
                    MediaPlace::NewTrack(place) => self.add_track_at(seating.home(), place),
                }
            }),
        };
        let placed = track.and_then(|track| self.insert_prepared_clip(track, half));
        debug_assert!(placed.is_ok(), "место выбрано свободным: {placed:?}");
        let mut group = self.with_partners(&[id], LinkPolicy::PreserveLinks);
        group.push(new);
        if self.link_clips(&group).is_err() {
            // На дорожке новой половины уже лежит другой участник связи: связываем только пару.
            let paired = self.link_clips(&[id, new]);
            debug_assert!(paired.is_ok(), "половины лежат на разных дорожках");
        }
    }
}

impl Clip {
    /// Показывает ли клип материал длиной `length` ровно целиком.
    pub(super) fn shows_all_of(&self, length: Time) -> bool {
        let end = self.source_range().end().ticks();
        self.motion() != ClipMotion::Hold
            && self.source_start() == Time::ZERO
            && (end - length.ticks()).abs() <= MATERIAL_ROUNDING.ticks()
    }
}

fn new_streams(compound: &super::Compound, montage: &MontageView) -> Vec<MediaKind> {
    let now = montage.streams();
    [MediaKind::Video, MediaKind::Audio]
        .into_iter()
        .filter(|stream| now.has(*stream) && !compound.streams.has(*stream))
        .collect()
}
