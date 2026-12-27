//! Правила одного монтажа: места клипов, материал, ключи, связи, переходы и маркеры.
use super::{
    Breaches, Rule,
    changes::{Changes, ClipApart, MontageApart, TrackApart},
};
use crate::model::{
    copies::MOST_ZONES,
    difference::DocumentObject,
    ids::ClipId,
    media::MediaSource,
    pins::MOST_PINS,
    project::{
        Clip, ClipContent, Compound, Project, Track,
        compound::{Look, MontageView},
        place::Place,
    },
    simulation::MOST_FORCES,
};
use std::collections::{BTreeSet, HashMap, HashSet};

impl Project {
    pub(super) fn check_montages(&self, changes: &Changes<'_>, found: &mut Breaches) {
        for apart in &changes.montages {
            let place = apart.place();
            for track in &apart.tracks {
                let object = DocumentObject::Track(track.track.id());
                let is_torn = !track.track.effects().has_whole_folders();
                found.note_if(is_torn, Rule::FolderTorn, place, object);
                check_order(place, track.track, found);
                check_links(place, track, found);
                for one in &track.clips {
                    self.check_clip(place, one.clip, found);
                    self.check_seat(place, (one.clip, track.track), found);
                }
            }
            check_main_track(apart, found);
            check_markers(apart, found);
            check_transitions(self, apart, found);
        }
        self.check_changed_sources(changes.before, found);
    }

    fn check_seat(&self, place: Place, (clip, track): (&Clip, &Track), found: &mut Breaches) {
        // О пропавшем материале сказано отдельно.
        let Ok(seating) = self.seating_of(clip) else {
            return;
        };
        let object = DocumentObject::Clip(clip.id());
        let is_misplaced = !seating.accepts(track.kind());
        found.note_if(is_misplaced, Rule::WrongTrack, place, object);
    }

    fn check_clip(&self, place: Place, clip: &Clip, found: &mut Breaches) {
        let object = DocumentObject::Clip(clip.id());
        let mut note = |is_broken, rule| found.note_if(is_broken, rule, place, object);
        note(clip.source_start().is_negative(), Rule::MaterialEnded);
        let mut places = clip.frames.iter().map(|(_, own)| own.place());
        let duration = clip.duration();
        let has_late_key = clip.validate_animation().is_err()
            || places.any(|place| place.keyframes.validate_duration(duration).is_err());
        note(has_late_key, Rule::KeyOutsideClip);
        note(!clip.style().is_finite(), Rule::NotANumber);
        note(!clip.has_one_way_to_move(), Rule::PathAndAxes);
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
}

/// Пары клипов дорожки, которые стали пересекаться, а в этом монтаже ещё не пересекались.
pub(super) fn new_overlaps(
    apart: &MontageApart<'_>,
    track: &TrackApart<'_>,
) -> BTreeSet<[ClipId; 2]> {
    let mut pairs = BTreeSet::new();
    for ClipApart { clip, .. } in track.clips.iter().filter(|one| one.is_elsewhere()) {
        for at in track.track.clip_indices_in_window(clip.start(), clip.end()) {
            let other = &track.track.clips()[at];
            if other.id() == clip.id() || !overlap(clip, other) {
                continue;
            }
            let mut pair = [clip.id(), other.id()];
            pair.sort_unstable();
            let is_known = apart.was.is_some_and(|was| was_covered(&was, pair));
            if !is_known {
                pairs.insert(pair);
            }
        }
    }
    pairs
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

/// Сколько времени дорожки занято дважды.
fn covered_twice(track: &Track) -> i64 {
    let clips = track.clips();
    let shared = clips.iter().enumerate().flat_map(|(at, clip)| {
        let next = clips[at + 1..].iter();
        let next = next.take_while(|next| next.start() < clip.end());
        next.map(|next| clip.end().min(next.end()).ticks() - next.start().ticks())
    });
    shared.sum()
}

/// На нижней видеодорожке клипы не накладывают, а слою эффектов там менять нечего.
fn check_main_track(apart: &MontageApart<'_>, found: &mut Breaches) {
    let Some((main, was_main)) = apart.main_track() else {
        return;
    };
    let mut layers: Vec<&Clip> = Vec::new();
    if !was_main {
        let tracks = apart.montage.tracks().iter();
        let track = tracks.filter(|track| track.id() == main);
        layers.extend(track.flat_map(Track::clips));
    }
    if let Some(track) = apart.tracks.iter().find(|track| track.track.id() == main) {
        layers.extend(track.clips.iter().map(|one| one.clip));
        // Старые проекты с наложением открываются такими. Разрезать или сдвинуть его вправе любая правка, и пары клипов у
        // него тогда другие; нельзя лишь накладывать больше прежнего.
        let was_covered = || track.was.map_or(0, covered_twice);
        let has_moved = track.clips.iter().any(ClipApart::is_elsewhere);
        if has_moved && covered_twice(track.track) > was_covered() {
            for pair in new_overlaps(apart, track) {
                let pair = pair.map(DocumentObject::Clip);
                found.note(Rule::SpotTaken, apart.place(), pair);
            }
        }
    }
    for layer in layers.into_iter().filter(|clip| clip.is_adjustment()) {
        let layer = DocumentObject::Clip(layer.id());
        found.note(Rule::LayerOnMainTrack, apart.place(), [layer]);
    }
}

fn check_order(place: Place, track: &Track, found: &mut Breaches) {
    let starts = track.clips().iter().map(Clip::start);
    if !starts.is_sorted() {
        let track = DocumentObject::Track(track.id());
        found.note(Rule::ClipsOutOfOrder, place, [track]);
    }
}

/// Связь — это клипы разных дорожек: картинка и её звук. При открытии файла второй участник на той же дорожке из связи
/// выпадает. Встретиться двое могут, только когда один из них пришёл на дорожку или в связь.
fn check_links(place: Place, apart: &TrackApart<'_>, found: &mut Breaches) {
    let has_come = |one: &ClipApart<'_>| {
        let link = one.clip.link();
        link.is_some() && one.was.is_none_or(|was| was.link() != link)
    };
    if !apart.clips.iter().any(has_come) {
        return;
    }
    let mut members = HashMap::new();
    for clip in apart.track.clips() {
        let Some(group) = clip.link() else {
            continue;
        };
        if let Some(other) = members.insert(group, clip.id()) {
            let pair = [other, clip.id()].map(DocumentObject::Clip);
            found.note(Rule::LinkOnOneTrack, place, pair);
        }
    }
}

fn check_markers(apart: &MontageApart<'_>, found: &mut Breaches) {
    if apart
        .was
        .is_some_and(|was| was.has_same_markers(&apart.montage))
    {
        return;
    }
    let markers = apart.montage.markers();
    for pair in markers.windows(2) {
        if pair[0].at() >= pair[1].at() {
            let pair = [pair[0].id(), pair[1].id()].map(DocumentObject::Marker);
            found.note(Rule::MarkersTogether, apart.place(), pair);
        }
    }
    for marker in markers {
        let object = DocumentObject::Marker(marker.id());
        let is_early = marker.at().is_negative();
        found.note_if(is_early, Rule::MarkerBeforeStart, apart.place(), object);
    }
}

/// Переход стоит на краях клипов: пока ни их, ни его не двигали, судить не о чем.
fn check_transitions(document: &Project, apart: &MontageApart<'_>, found: &mut Breaches) {
    let is_same = apart
        .was
        .is_some_and(|was| was.has_same_transitions(&apart.montage));
    if apart.montage.transitions().is_empty() || is_same && !apart.is_rearranged() {
        return;
    }
    let Ok(opened) = document.opened_at(apart.sequence) else {
        return;
    };
    for transition in opened.misplaced_transitions() {
        let object = DocumentObject::Transition(transition);
        found.note(Rule::TransitionMisplaced, apart.place(), [object]);
    }
}
