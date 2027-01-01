//! Проект, на котором испытывают весь язык, и то, чем его портят и перебирают.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]
pub mod random;
pub mod spoil;

pub use operations::demo::*;

use document::model::{
    difference::DocumentObject,
    ids::{
        ClipId, CompoundId, EffectId, InstrumentId, MarkerId, MaskId, MediaId, NoteId,
        ObjectId as ObjectNumber, PatternId, TableId, TrackId, TransitionId,
    },
};
use property::Id;

/// Объект нужного вида: путь к полю от номера не зависит.
pub fn sample(kind: &str) -> DocumentObject {
    let one = 1;
    match kind {
        "clip" => DocumentObject::Clip(ClipId::from_value(one)),
        "track" => DocumentObject::Track(TrackId::from_value(one)),
        "effect" => DocumentObject::Effect(EffectId::from_value(one)),
        "mask" => DocumentObject::Mask(MaskId::from_value(one)),
        "transition" => DocumentObject::Transition(TransitionId::from_value(one)),
        "marker" => DocumentObject::Marker(MarkerId::from_value(one)),
        "media" => DocumentObject::Media(MediaId::from_value(one)),
        "compound" => DocumentObject::Compound(CompoundId::from_value(one)),
        "look" => DocumentObject::Look {
            compound: CompoundId::from_value(one),
            look: Id::new("look-1").unwrap(),
        },
        "format" => DocumentObject::Format(Id::new("format-1").unwrap()),
        "table" => DocumentObject::Table(TableId::from_value(one)),
        "tracked_object" => DocumentObject::Tracked(ObjectNumber::from_value(one)),
        "instrument" => DocumentObject::Instrument(InstrumentId::from_value(one)),
        "pattern" => DocumentObject::Pattern(PatternId::from_value(one)),
        "note" => DocumentObject::Note(NoteId::from_value(one)),
        other => panic!("вида «{other}» проверка не знает"),
    }
}
