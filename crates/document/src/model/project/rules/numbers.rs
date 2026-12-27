//! Номера: один номер — один объект, и каждый уже выдан.
//!
//! Счётчик выдаёт номера по возрастанию, поэтому созданное сейчас с прежним столкнуться не может. Весь документ обходят,
//! только если появился объект со старым номером: его вернула отмена или принесло слияние.
use super::{Breaches, Rule};
use crate::model::{
    difference::DocumentObject,
    ids::{EffectId, MaskId},
    project::{Clip, Project, Track, place::Place},
};
use std::collections::{HashMap, HashSet};

/// Номера всего, что на дорожках не стоит, вместе с теми, кто их носит.
fn listed(document: &Project) -> impl Iterator<Item = (u64, DocumentObject)> + '_ {
    let media = document.media_sources().iter().map(|source| source.id());
    let compounds = document.compounds().iter().map(|compound| compound.id());
    let objects = document.objects.iter().map(|object| object.id());
    let tables = document.tables.iter().map(|table| table.id());
    let montages = || document.sequences().map(|(_, montage)| montage);
    let markers = montages().flat_map(|montage| montage.markers());
    let markers = markers.map(|marker| marker.id());
    let transitions = montages().flat_map(|montage| montage.transitions());
    let transitions = transitions.map(|transition| transition.id());
    media
        .map(|id| (id.value(), DocumentObject::Media(id)))
        .chain(compounds.map(|id| (id.value(), DocumentObject::Compound(id))))
        .chain(objects.map(|id| (id.value(), DocumentObject::Tracked(id))))
        .chain(tables.map(|id| (id.value(), DocumentObject::Table(id))))
        .chain(markers.map(|id| (id.value(), DocumentObject::Marker(id))))
        .chain(transitions.map(|id| (id.value(), DocumentObject::Transition(id))))
}

fn of_track(track: &Track) -> impl Iterator<Item = (u64, DocumentObject)> + '_ {
    let own = (track.id().value(), DocumentObject::Track(track.id()));
    let effects = track.effects().instances().iter();
    let effects = effects.map(|effect| effect_number(effect.id()));
    std::iter::once(own)
        .chain(effects)
        .chain(track.clips().iter().flat_map(of_clip))
}

fn of_clip(clip: &Clip) -> impl Iterator<Item = (u64, DocumentObject)> + '_ {
    let own = (clip.id().value(), DocumentObject::Clip(clip.id()));
    let effects = clip.effects().instances().iter();
    let effects = effects.map(|effect| effect_number(effect.id()));
    let masks = clip.all_masks().map(|(_, mask)| mask_number(mask.id()));
    std::iter::once(own).chain(effects).chain(masks)
}

fn effect_number(id: EffectId) -> (u64, DocumentObject) {
    (id.value(), DocumentObject::Effect(id))
}

fn mask_number(id: MaskId) -> (u64, DocumentObject) {
    (id.value(), DocumentObject::Mask(id))
}

impl Project {
    pub(super) fn check_numbers(&self, before: Option<&Self>, found: &mut Breaches) {
        let next = self.free_number();
        let Some(before) = before else {
            return check_all(self, next, found);
        };
        let known = before.free_number();
        let mut fresh = HashSet::new();
        let mut is_suspicious = false;
        let mut meet = |number: u64, object| {
            // Старый номер на новом месте — чаще всего клип, который просто переехал.
            is_suspicious |= number < known || !fresh.insert(number);
            found.note_if(number >= next, Rule::NumberNotIssued, Place::MAIN, object);
        };
        for (_, track, was) in self.tracks_apart(before) {
            let earlier: HashSet<u64> = was
                .into_iter()
                .flat_map(of_track)
                .map(|(number, _)| number)
                .collect();
            of_track(track)
                .filter(|(number, _)| !earlier.contains(number))
                .for_each(|(number, object)| meet(number, object));
        }
        // Остальные списки коротки: их сверяют целиком.
        let earlier: HashSet<u64> = listed(before).map(|(number, _)| number).collect();
        listed(self)
            .filter(|(number, _)| !earlier.contains(number))
            .for_each(|(number, object)| meet(number, object));
        if is_suspicious {
            check_all(self, next, found);
        }
    }
}

/// Номера клипов видов графики сюда не входят: клип вида — тот же клип.
fn check_all(document: &Project, next: u64, found: &mut Breaches) {
    let tracks = document
        .sequences()
        .flat_map(|(_, montage)| montage.tracks());
    let mut met = HashMap::new();
    for (number, object) in listed(document).chain(tracks.flat_map(of_track)) {
        if let Some(other) = met.insert(number, object) {
            found.note(Rule::NumberTwice, Place::MAIN, [other, object]);
        }
        found.note_if(number >= next, Rule::NumberNotIssued, Place::MAIN, object);
    }
}
