//! Правила одного монтажа: места клипов, материал, ключи, связи, переходы и маркеры.
use super::{Breaches, Rule};
use crate::model::{
    copies::MOST_ZONES,
    difference::DocumentObject,
    ids::{ClipId, TrackId},
    media::MediaSource,
    pins::MOST_PINS,
    project::{
        Clip, ClipContent, Compound, Project, SequenceId, Track,
        compound::{Look, MontageView},
        place::Place,
        placement::main_track_of,
        writing::Earlier,
    },
    simulation::MOST_FORCES,
    time::Time,
};
use std::collections::{HashMap, HashSet};

/// Дорожка, которой в прежнем документе нет под тем же указателем, и какой она была.
type TrackApart<'a> = (SequenceId, &'a Track, Option<&'a Track>);

impl Project {
    /// Изменённые дорожки всех монтажей.
    pub(in crate::model::project) fn tracks_apart<'a>(
        &'a self,
        before: &'a Self,
    ) -> impl Iterator<Item = TrackApart<'a>> {
        self.sequences().flat_map(|(sequence, montage)| {
            let twin = before.montage(sequence);
            let is_same = twin.is_some_and(|twin| twin.is_same(&montage));
            let earlier = Earlier::new(twin.map_or(&[], |twin| twin.tracks()));
            let tracks = montage.tracks().iter().enumerate();
            tracks
                .filter(move |_| !is_same)
                .filter_map(move |(row, track)| {
                    let was = earlier.track(row, track.id());
                    let is_same = was.is_some_and(|was| was.is_same(track));
                    (!is_same).then_some((sequence, track, was))
                })
        })
    }

    /// Клипы дорожки, которых в её прежнем виде под тем же указателем нет.
    pub(in crate::model::project) fn clips_apart<'a>(
        track: &'a Track,
        was: Option<&'a Track>,
    ) -> impl Iterator<Item = &'a Clip> {
        let earlier = Earlier::new(was.map_or(&[], std::slice::from_ref));
        let clips = track.clips().iter().enumerate();
        clips.filter_map(move |(at, clip)| {
            let known = earlier.clip(0, at, clip);
            (!known.is_some_and(|known| known.is_same(clip))).then_some(clip)
        })
    }

    pub(super) fn check_montages(&self, before: Option<&Self>, found: &mut Breaches) {
        let nothing = Self::new(self.settings);
        let earlier = before.unwrap_or(&nothing);
        for (sequence, track, was) in self.tracks_apart(earlier) {
            let place = Place::of(sequence);
            check_order(place, track, found);
            let object = DocumentObject::Track(track.id());
            let is_torn = !track.effects().has_whole_folders();
            found.note_if(is_torn, Rule::FolderTorn, place, object);
            for clip in Self::clips_apart(track, was) {
                self.check_clip(place, clip, found);
                let seating = self.seating_of(clip);
                let is_seated = seating.is_ok_and(|seating| seating.accepts(track.kind()));
                let object = DocumentObject::Clip(clip.id());
                // О пропавшем материале сказано отдельно.
                let is_misplaced = !is_seated && seating.is_ok();
                found.note_if(is_misplaced, Rule::WrongTrack, place, object);
            }
        }
        self.check_changed_sources(earlier, found);
        self.each_new_overlap(before, |sequence, track, [one, other]| {
            if self.is_main_of(sequence, track) {
                let clips = [one, other].map(DocumentObject::Clip);
                found.note(Rule::SpotTaken, Place::of(sequence), clips);
            }
        });
        for (sequence, montage) in self.sequences() {
            let twin = earlier.montage(sequence);
            if !twin.is_some_and(|twin| twin.is_same(&montage)) {
                self.check_montage(sequence, &montage, found);
            }
        }
    }

    /// Кадр монтажа `sequence`, в котором лежит дорожка: нижняя видеодорожка — главная.
    fn is_main_of(&self, sequence: SequenceId, track: TrackId) -> bool {
        let montage = self.montage(sequence);
        montage.and_then(|montage| main_track_of(montage.tracks())) == Some(track)
    }

    fn check_clip(&self, place: Place, clip: &Clip, found: &mut Breaches) {
        let object = DocumentObject::Clip(clip.id());
        let mut note = |is_broken, rule| found.note_if(is_broken, rule, place, object);
        note(clip.source_start().is_negative(), Rule::MaterialEnded);
        note(clip.validate_animation().is_err(), Rule::KeyOutsideClip);
        note(!clip.style().is_finite(), Rule::NotANumber);
        note(!clip.has_suitable_motions(), Rule::MotionUnsuited);
        note(!clip.effects().has_whole_folders(), Rule::FolderTorn);
        note(has_too_many_marks(clip), Rule::TooManyMarks);
        if let Some(rule) = self.material_breach(clip) {
            note(true, rule);
        }
    }

    /// Есть ли у клипа материал, который он показывает.
    fn material_breach(&self, clip: &Clip) -> Option<Rule> {
        match clip.content() {
            ClipContent::Compound(compound) => {
                let is_known = self.compound(*compound).is_some();
                (!is_known).then_some(Rule::MaterialMissing)
            }
            ClipContent::Media(media) => {
                let source = self.media_source(*media);
                let Some(source) = source.filter(|it| it.streams().has(clip.stream())) else {
                    return Some(Rule::MaterialMissing);
                };
                let fits = clip.fits_material(source.duration());
                (!fits).then_some(Rule::MaterialEnded)
            }
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Force
            | ClipContent::Adjustment
            | ClipContent::Group { .. } => None,
        }
    }

    /// Файл стал короче, потерял поток или ушёл: сами клипы при этом прежние, а показывать им нечего.
    fn check_changed_sources(&self, earlier: &Self, found: &mut Breaches) {
        if self.media.is_same(&earlier.media) {
            return;
        }
        for source in self.media_sources() {
            let object = DocumentObject::Media(source.id());
            let is_torn = !source.corrections().has_whole_folders();
            found.note_if(is_torn, Rule::FolderTorn, Place::MAIN, object);
        }
        let same = |source: &MediaSource| {
            let now = self.media_source(source.id());
            now.is_some_and(|now| {
                (now.duration(), now.streams()) == (source.duration(), source.streams())
            })
        };
        let other: HashSet<_> = earlier
            .media_sources()
            .iter()
            .filter(|source| !same(source))
            .map(MediaSource::id)
            .collect();
        if other.is_empty() {
            return;
        }
        for (sequence, montage) in self.sequences() {
            for clip in montage.clips() {
                let is_touched = clip
                    .media_source()
                    .is_some_and(|media| other.contains(&media));
                if let Some(rule) = is_touched.then(|| self.material_breach(clip)).flatten() {
                    found.note(rule, Place::of(sequence), [DocumentObject::Clip(clip.id())]);
                }
            }
        }
    }

    /// Связи, переходы и маркеры: их судят по всему монтажу, но в нём таких немного.
    fn check_montage(&self, sequence: SequenceId, montage: &MontageView<'_>, found: &mut Breaches) {
        let place = Place::of(sequence);
        check_links(place, montage, found);
        for pair in montage.markers().windows(2) {
            if pair[0].at() >= pair[1].at() {
                let pair = [pair[0].id(), pair[1].id()].map(DocumentObject::Marker);
                found.note(Rule::MarkersTogether, place, pair);
            }
        }
        for marker in montage.markers() {
            let object = DocumentObject::Marker(marker.id());
            let is_early = marker.at().is_negative();
            found.note_if(is_early, Rule::MarkerBeforeStart, place, object);
        }
        if let Some(main) = main_track_of(montage.tracks()) {
            let tracks = montage.tracks().iter().filter(|track| track.id() == main);
            for layer in tracks
                .flat_map(Track::clips)
                .filter(|clip| clip.is_adjustment())
            {
                let layer = DocumentObject::Clip(layer.id());
                found.note(Rule::LayerOnMainTrack, place, [layer]);
            }
        }
        let is_apart = montage.transitions().is_empty();
        let Some(opened) = (!is_apart).then(|| self.opened_at(sequence).ok()).flatten() else {
            return;
        };
        for transition in opened.misplaced_transitions() {
            let object = DocumentObject::Transition(transition);
            found.note(Rule::TransitionMisplaced, place, [object]);
        }
    }

    /// Виды графики: клип вида стоит там же, где клип основы, и ключи у него внутри клипа.
    pub(super) fn check_looks(&self, place: Place, compound: &Compound, found: &mut Breaches) {
        let montage = self.montage(place.sequence).into_iter();
        let base: HashMap<ClipId, &Clip> = montage
            .flat_map(|montage| montage.clips())
            .map(|clip| (clip.id(), clip))
            .collect();
        // Один вид — это сама основа, и списка у неё нет, а первый в списке своего не помнит.
        let is_alone = compound.looks().len() == 1;
        let mut own = compound.looks().first().into_iter().flat_map(Look::clips);
        let object = DocumentObject::Compound(compound.id());
        let is_astray = is_alone || own.next().is_some();
        found.note_if(is_astray, Rule::LookAstray, place, object);
        for look in compound.looks() {
            let place = Place {
                look: Some(look.id()),
                ..place
            };
            for clip in Look::clips(look) {
                let object = DocumentObject::Clip(clip.id());
                let is_beside = base
                    .get(&clip.id())
                    .is_some_and(|base| clip.is_placed_like(base));
                found.note_if(!is_beside, Rule::LookAstray, place, object);
                self.check_clip(place, clip, found);
            }
        }
    }

    /// Обходит пары клипов одной дорожки, которые стали пересекаться. Без `before` новой считается каждая.
    pub(super) fn each_new_overlap(
        &self,
        before: Option<&Self>,
        mut meet: impl FnMut(SequenceId, TrackId, [ClipId; 2]),
    ) {
        let nothing = Self::new(self.settings);
        for (sequence, track, was) in self.tracks_apart(before.unwrap_or(&nothing)) {
            for clip in Self::clips_apart(track, was) {
                for at in track.clip_indices_in_window(clip.start(), clip.end()) {
                    let other = &track.clips()[at];
                    let is_pair = other.id() != clip.id();
                    if !is_pair || !overlap(clip, other) {
                        continue;
                    }
                    let mut pair = [clip.id(), other.id()];
                    pair.sort_unstable();
                    let known = before.and_then(|before| before.montage(sequence));
                    if !known.is_some_and(|known| was_covered(&known, pair)) {
                        meet(sequence, track.id(), pair);
                    }
                }
            }
        }
    }
}

/// Больше ли на клипе булавок, зон или сил, чем бывает: из файла лишние не возвращаются.
fn has_too_many_marks(clip: &Clip) -> bool {
    let forces = match clip.content() {
        ClipContent::Simulation(particles) => particles.forces().count(),
        _ => 0,
    };
    let zones = clip.copies().map_or(0, |copies| copies.zones().count());
    let pins = clip.pins().map_or(0, |pins| pins.numbers().count());
    pins > MOST_PINS || zones > MOST_ZONES || forces > MOST_FORCES
}

fn overlap(one: &Clip, other: &Clip) -> bool {
    one.timeline().intersects(other.timeline())
}

/// Стояла ли эта пара друг на друге на одной дорожке и раньше.
fn was_covered(montage: &MontageView<'_>, pair: [ClipId; 2]) -> bool {
    montage.tracks().iter().any(|track| {
        let clips = pair.map(|clip| track.clip(clip));
        matches!(clips, [Some(one), Some(other)] if overlap(one, other))
    })
}

fn check_order(place: Place, track: &Track, found: &mut Breaches) {
    let starts = track.clips().iter().map(Clip::start);
    if !starts.is_sorted_by(|one: &Time, next: &Time| one <= next) {
        let track = DocumentObject::Track(track.id());
        found.note(Rule::ClipsOutOfOrder, place, [track]);
    }
}

/// Связь — это клипы разных дорожек: картинка и её звук. При открытии файла второй участник на той же дорожке из связи
/// выпадает.
fn check_links(place: Place, montage: &MontageView<'_>, found: &mut Breaches) {
    let mut members = HashMap::new();
    for track in montage.tracks() {
        for clip in track.clips() {
            let Some(group) = clip.link() else {
                continue;
            };
            if let Some(other) = members.insert((group, track.id()), clip.id()) {
                let pair = [other, clip.id()].map(DocumentObject::Clip);
                found.note(Rule::LinkOnOneTrack, place, pair);
            }
        }
    }
}
