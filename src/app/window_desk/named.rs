//! Объекты, которые назвала программа. Открыть и выбрать можно только то, что стоит в открытом монтаже: о стоящем в другом месте
//! отказ говорит, где оно.
use super::super::EditorApp;
use crate::{
    model::{
        difference::DocumentObject,
        ids::ClipId,
        project::{Clip, Place, Project, SequenceId},
    },
    state::client_view::Seat,
};
use kernel::reasons;
use operations::{object_name, object_of, place_name, reasons as language};
use protocol::{ObjectId, Refusal, RefusalCode};
use std::sync::Arc;

/// Место, где ищут: открытое сейчас или то, которое просят открыть.
pub(super) struct Ground {
    pub(super) seat: Seat,
    pub(super) document: Arc<Project>,
}

/// Клип, которому принадлежит названное, или он сам.
pub(super) fn owner_among<'a>(
    clips: impl IntoIterator<Item = &'a Clip>,
    object: DocumentObject,
) -> Option<ClipId> {
    let owns = |clip: &Clip| match object {
        DocumentObject::Clip(id) => clip.id() == id,
        DocumentObject::Effect(effect) => clip.effects().instance(effect).is_some(),
        DocumentObject::Mask(mask) => clip.mask(mask).is_some(),
        DocumentObject::Pin { clip: owner, pin } => {
            clip.id() == owner
                && clip
                    .pins()
                    .is_some_and(|pins| pins.numbers().any(|own| own == pin))
        }
        DocumentObject::Zone { clip: owner, zone } => {
            clip.id() == owner
                && clip
                    .copies()
                    .is_some_and(|copies| copies.zones().any(|own| own == zone))
        }
        DocumentObject::Force { clip: owner, force } => {
            clip.id() == owner
                && clip
                    .simulation()
                    .is_some_and(|simulation| simulation.forces().any(|own| own == force))
        }
        _ => false,
    };
    clips.into_iter().find(|clip| owns(clip)).map(Clip::id)
}

fn open_clips(document: &Project) -> impl Iterator<Item = &Clip> {
    document.tracks().iter().flat_map(|track| track.clips())
}

/// Есть ли это в открытом монтаже документа.
fn is_open(document: &Project, object: DocumentObject) -> bool {
    match object {
        DocumentObject::Transition(id) => document.transitions().iter().any(|own| own.id() == id),
        DocumentObject::Marker(id) => document.markers().iter().any(|own| own.id() == id),
        DocumentObject::Table(id) => document.tables().get(id).is_some(),
        DocumentObject::Tracked(id) => document.tracked_objects().get(id).is_some(),
        _ => owner_among(open_clips(document), object).is_some(),
    }
}

/// В каком из монтажей документа это стоит.
fn montage_of(document: &Project, object: DocumentObject) -> Option<SequenceId> {
    if is_open(document, object) {
        return Some(document.open_sequence());
    }
    let mut montages = document.sequences();
    let found = montages.find(|(_, montage)| match object {
        DocumentObject::Transition(id) => montage.transitions().iter().any(|own| own.id() == id),
        DocumentObject::Marker(id) => montage.markers().iter().any(|own| own.id() == id),
        _ => owner_among(montage.clips(), object).is_some(),
    });
    found.map(|(sequence, _)| sequence)
}

/// Как отказать, если такого нет нигде.
const fn missing(object: DocumentObject) -> &'static str {
    match object {
        DocumentObject::Effect(_) => language::EFFECT_NOT_FOUND,
        DocumentObject::Mask(_) => language::MASK_NOT_FOUND,
        DocumentObject::Pin { .. } => language::PIN_NOT_FOUND,
        DocumentObject::Zone { .. } => language::ZONE_NOT_FOUND,
        DocumentObject::Force { .. } => language::FORCE_NOT_FOUND,
        DocumentObject::Tracked(_) => language::TRACKED_OBJECT_NOT_FOUND,
        DocumentObject::Table(_) => language::TABLE_NOT_FOUND,
        DocumentObject::Transition(_) => language::TRANSITION_NOT_FOUND,
        DocumentObject::Marker(_) => language::MARKER_NOT_FOUND,
        _ => language::CLIP_NOT_FOUND,
    }
}

impl EditorApp {
    pub(super) fn open_ground(&self) -> Ground {
        Ground {
            seat: self.controller.seat(),
            document: Arc::new(self.controller.document().clone()),
        }
    }

    /// Названное, если оно стоит в открытом монтаже этого места.
    pub(super) fn named(
        &self,
        ground: &Ground,
        name: &ObjectId,
        field: &str,
    ) -> Result<DocumentObject, Refusal> {
        let object = object_of(name).map_err(|fault| Refusal::from(fault).in_field(field))?;
        if is_open(&ground.document, object) {
            return Ok(object);
        }
        Err(self.not_here(ground, object).in_field(field))
    }

    /// То же, но только клип.
    pub(super) fn named_clip(
        &self,
        ground: &Ground,
        name: &ObjectId,
        field: &str,
    ) -> Result<ClipId, Refusal> {
        match self.named(ground, name, field)? {
            DocumentObject::Clip(clip) => Ok(clip),
            _ => Err(wrong_kind(name).in_field(field)),
        }
    }

    /// Почему этого здесь нет: стоит в другом монтаже, в другой ветке или не существует.
    fn not_here(&self, ground: &Ground, object: DocumentObject) -> Refusal {
        let refusal = |code, reason, seat: Seat| {
            let place = place_name(seat.place, seat.variant);
            let refusal = Refusal::new(code).because(reason);
            // Адрес состоит из чисел и имён: записаться ему ничто не мешает.
            let place = serde_json::to_value(place).unwrap_or_default();
            refusal.about(object_name(object)).with("place", place)
        };
        if let Some(sequence) = montage_of(&ground.document, object) {
            let there = ground.seat.at(Place::of(sequence));
            let reason = reasons::WINDOW_OTHER_MONTAGE;
            return refusal(RefusalCode::NotAllowedHere, reason, there);
        }
        let others = self.controller.variants().iter().map(|own| own.id);
        let others = others.filter(|variant| *variant != ground.seat.variant);
        for variant in others {
            let seat = Seat {
                variant,
                place: Place::MAIN,
            };
            // Ветку могли убрать только что: искать в ней уже нечего.
            let Ok(document) = self.controller.read_from(seat) else {
                continue;
            };
            if let Some(sequence) = montage_of(&document, object) {
                let there = seat.at(Place::of(sequence));
                let reason = reasons::WINDOW_OTHER_VARIANT;
                return refusal(RefusalCode::NotAllowedHere, reason, there);
            }
        }
        let lost = Refusal::new(RefusalCode::NotFound).because(missing(object));
        lost.about(object_name(object))
    }
}

pub(super) fn wrong_kind(name: &ObjectId) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Malformed).because(language::OBJECT_WRONG_KIND);
    refusal.about(name.clone())
}
