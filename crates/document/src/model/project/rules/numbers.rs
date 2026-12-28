//! Номера: один номер — один объект, и каждый уже выдан.
//!
//! Счётчик выдаёт номера по возрастанию, поэтому созданное сейчас с прежним столкнуться не может. Весь документ обходят,
//! только если появился объект со старым номером: его вернула отмена, принесло слияние или правка скопировала вещь вместе
//! с номером.
use super::{
    Breaches, Rule,
    changes::{Changes, MontageApart},
};
use crate::model::{
    creative::EffectStack,
    difference::DocumentObject,
    project::{Clip, Project, Track, compound::MontageView, place::Place},
};
use std::collections::{HashMap, HashSet};

/// Номер и тот, кто его носит. Папку и движение называют по их клипу: своего имени у них нет.
type Numbered = (u64, DocumentObject);

/// Номера всех, кто на дорожках не стоит. Чьи списки у документов общие, тех не перечисляют.
fn listed_apart<'a>(
    one: &'a Project,
    other: Option<&'a Project>,
) -> impl Iterator<Item = Numbered> + 'a {
    let has = |is_same: fn(&Project, &Project) -> bool| other.is_none_or(|it| !is_same(one, it));
    let media = has(|one, other| one.media.is_same(&other.media)).then(|| one.media_sources());
    let compounds = has(|one, other| one.compounds.has_same_list(&other.compounds));
    let compounds = compounds.then(|| one.compounds());
    let objects = has(|one, other| one.objects.is_same(&other.objects));
    let objects = objects.then(|| one.objects.iter());
    let tables = has(|one, other| one.tables.is_same(&other.tables)).then(|| one.tables.iter());
    let band = has(|one, other| one.band.is_same(&other.band)).then_some(&one.band);
    let instruments = band.into_iter().flat_map(|band| band.instruments().iter());
    let instruments = instruments.map(|(id, _)| (id.value(), DocumentObject::Instrument(id)));
    let patterns = band.into_iter().flat_map(|band| band.patterns().iter());
    let patterns = patterns.flat_map(|(id, pattern)| {
        let own = (id.value(), DocumentObject::Pattern(id));
        let notes = pattern.notes();
        let notes = notes.map(|(_, note, _)| (note.value(), DocumentObject::Note(note)));
        std::iter::once(own).chain(notes)
    });
    let sources = media.into_iter().flatten().flat_map(|source| {
        let own = (source.id().value(), DocumentObject::Media(source.id()));
        std::iter::once(own).chain(of_stack(source.corrections()))
    });
    let compounds = compounds.into_iter().flatten().map(|one| one.id());
    let objects = objects.into_iter().flatten().map(|object| object.id());
    let tables = tables.into_iter().flatten().map(|table| table.id());
    sources
        .chain(compounds.map(|id| (id.value(), DocumentObject::Compound(id))))
        .chain(objects.map(|id| (id.value(), DocumentObject::Tracked(id))))
        .chain(tables.map(|id| (id.value(), DocumentObject::Table(id))))
        .chain(instruments)
        .chain(patterns)
}

/// То же о маркерах и переходах монтажа.
fn marked_apart<'a>(
    one: MontageView<'a>,
    other: Option<MontageView<'_>>,
) -> impl Iterator<Item = Numbered> + 'a {
    let markers = !other.is_some_and(|other| one.has_same_markers(&other));
    let markers = markers.then(|| one.markers()).into_iter().flatten();
    let transitions = !other.is_some_and(|other| one.has_same_transitions(&other));
    let transitions = transitions.then(|| one.transitions()).into_iter().flatten();
    markers
        .map(|marker| (marker.id().value(), DocumentObject::Marker(marker.id())))
        .chain(transitions.map(|one| (one.id().value(), DocumentObject::Transition(one.id()))))
}

/// Сама дорожка и её эффекты, без клипов.
fn of_track(track: &Track) -> impl Iterator<Item = Numbered> + '_ {
    let own = (track.id().value(), DocumentObject::Track(track.id()));
    std::iter::once(own).chain(of_stack(track.effects()))
}

/// Эффекты вместе с их масками.
fn of_stack(effects: &EffectStack) -> impl Iterator<Item = Numbered> + '_ {
    effects.instances().iter().flat_map(|effect| {
        let own = (effect.id().value(), DocumentObject::Effect(effect.id()));
        let masks = effect.masks().masks().iter();
        let masks = masks.map(|mask| (mask.id().value(), DocumentObject::Mask(mask.id())));
        std::iter::once(own).chain(masks)
    })
}

fn of_clip(clip: &Clip) -> impl Iterator<Item = Numbered> + '_ {
    let own = DocumentObject::Clip(clip.id());
    let masks = clip.masks.masks().iter().chain(clip.silhouette.masks());
    let masks = masks.map(|mask| (mask.id().value(), DocumentObject::Mask(mask.id())));
    let motions = clip.motions().as_slice().iter();
    let folders = clip.effects().folders().iter();
    std::iter::once((clip.id().value(), own))
        .chain(masks)
        .chain(of_stack(clip.effects()))
        .chain(motions.map(move |motion| (motion.id().value(), own)))
        .chain(folders.map(move |folder| (folder.id.value(), own)))
}

/// Номера изменённых частей монтажа: какими они стали и какими были.
fn montage_apart(apart: &MontageApart<'_>) -> [Vec<Numbered>; 2] {
    let tracks = apart.tracks.iter().flat_map(|one| of_track(one.track));
    let clips = apart.clips().flat_map(|one| of_clip(one.clip));
    let now = marked_apart(apart.montage, apart.was);
    let was = apart.was.into_iter();
    let was = was.flat_map(|was| marked_apart(was, Some(apart.montage)));
    let earlier = apart
        .earlier_tracks
        .iter()
        .flat_map(|track| of_track(track));
    let earlier_clips = apart.earlier_clips.iter().flat_map(|clip| of_clip(clip));
    [
        now.chain(tracks).chain(clips).collect(),
        was.chain(earlier).chain(earlier_clips).collect(),
    ]
}

pub(super) fn check_numbers(changes: &Changes<'_>, found: &mut Breaches) {
    let (now, before) = (changes.now, changes.before);
    let (next, known) = (now.free_number(), before.free_number());
    let mut numbers: Vec<Numbered> = listed_apart(now, Some(before)).collect();
    let earlier = listed_apart(before, Some(now)).map(|(number, _)| number);
    let mut earlier: HashSet<u64> = earlier.collect();
    for apart in &changes.montages {
        let [own, was] = montage_apart(apart);
        numbers.extend(own);
        earlier.extend(was.into_iter().map(|(number, _)| number));
    }
    let mut met = HashSet::new();
    let mut is_suspicious = false;
    for (number, object) in numbers {
        found.note_if(number >= next, Rule::NumberNotIssued, Place::MAIN, object);
        // Старый номер, который изменённому раньше не принадлежал, мог остаться и у прежнего хозяина.
        let has_come = number < known && !earlier.contains(&number);
        is_suspicious |= has_come || !met.insert(number);
    }
    if is_suspicious {
        check_all(now, found);
    }
}

/// Номера клипов видов графики сюда не входят: клип вида — тот же клип.
fn check_all(document: &Project, found: &mut Breaches) {
    let montages = || document.sequences().map(|(_, montage)| montage);
    let tracks = || montages().flat_map(|montage| montage.tracks());
    let clips = || tracks().flat_map(Track::clips);
    let numbers = listed_apart(document, None)
        .chain(montages().flat_map(|montage| marked_apart(montage, None)))
        .chain(tracks().flat_map(of_track))
        .chain(clips().flat_map(of_clip));
    let mut met = HashMap::new();
    for (number, object) in numbers {
        if let Some(other) = met.insert(number, object) {
            found.note(Rule::NumberTwice, Place::MAIN, [other, object]);
        }
    }
    // Связь и общая правка — тоже номера, но их носят все участники сразу.
    for clip in clips() {
        let effects = clip.effects().instances().iter();
        let shared = effects.filter_map(|effect| effect.shared());
        let shared = shared.map(|shared| shared.id.value());
        let common = clip.link().map(|link| link.value());
        for number in common.into_iter().chain(shared) {
            if let Some(other) = met.get(&number) {
                let clip = DocumentObject::Clip(clip.id());
                found.note(Rule::NumberTwice, Place::MAIN, [*other, clip]);
            }
        }
    }
}
