//! Входы событий из `node.toml`: удары и ноты.
use super::{
    Carried, HitPort, Length, NodeError, NotePort, Place, Problem, ReachFrom,
    description::{Outcome, at, extent, knobs, length},
    fields::{HitFields, LengthField, NoteFields, ReachFromField},
};
use property::{Id, Knob, description::expected};

/// Больше голосов разом не нужно ни оркестру, ни граду, а место в таблице чисел они занимают всегда.
const MAX_VOICES: u32 = 256;
/// Короче пяти тысячных секунды звук обрывается со щелчком.
const USUAL_FADE: Length = Length::Seconds(0.005);

pub(super) fn hit_port(fields: HitFields, knobs: &[Knob]) -> Outcome<HitPort> {
    let keeps = kept("hits", &fields.keeps, knobs)?;
    Ok(HitPort {
        reach: extent(fields.reach, knobs).map_err(|problem| at("hits", problem))?,
        most: voices("hits", fields.most)?,
        // Удар без объявленного угасания обрывается сразу: так жили узлы, написанные до того, как оно появилось.
        fade: fade("hits", fields.fade, Length::Frames(0))?,
        carried: Carried::list(&keeps, &[]),
        keeps: ids(&keeps),
    })
}

pub(super) fn note_port(text: &str, fields: NoteFields, own: &[Knob]) -> Outcome<NotePort> {
    let keeps = kept("notes", &fields.keeps, own)?;
    let expression = knobs(text, fields.expression)?;
    Ok(NotePort {
        reach: extent(fields.reach, own).map_err(|problem| at("notes", problem))?,
        reach_from: match fields.reach_from {
            ReachFromField::Release => ReachFrom::Release,
            ReachFromField::Start => ReachFrom::Start,
        },
        octave: octave(fields.octave)?,
        most: voices("notes", fields.most)?,
        fade: fade("notes", fields.fade, USUAL_FADE)?,
        carried: Carried::list(&keeps, &expression),
        keeps: ids(&keeps),
        expression,
    })
}

fn ids(knobs: &[&Knob]) -> Vec<Id> {
    knobs.iter().map(|knob| knob.id()).collect()
}

/// Дальше четырёх октав от средней нот уже не бывает.
const FARTHEST_OCTAVE: i8 = 4;

fn octave(octave: i8) -> Outcome<i8> {
    if octave.abs() <= FARTHEST_OCTAVE {
        Ok(octave)
    } else {
        Err(at("notes", expected("octave", "from -4 to 4")))
    }
}

fn voices(port: &'static str, most: u32) -> Outcome<u32> {
    if (1..=MAX_VOICES).contains(&most) {
        Ok(most)
    } else {
        Err(at(port, expected("most", "from 1 to 256")))
    }
}

fn fade(port: &'static str, field: Option<LengthField>, usual: Length) -> Outcome<Length> {
    field
        .map_or(Ok(usual), length)
        .map_err(|problem| at(port, problem))
}

fn kept<'a>(port: &'static str, names: &[String], knobs: &'a [Knob]) -> Outcome<Vec<&'a Knob>> {
    let mut kept: Vec<&Knob> = Vec::with_capacity(names.len());
    for name in names {
        let knob = knobs.iter().find(|knob| knob.id().as_str() == name);
        let Some(knob) = knob else {
            return Err(NodeError::new(
                Place::Field(port),
                Problem::UnknownKept(name.clone()),
            ));
        };
        if kept.iter().any(|known| known.id() == knob.id()) {
            return Err(at(port, expected("keeps", "each knob once")));
        }
        kept.push(knob);
    }
    Ok(kept)
}
