//! Ноты и ручки инструментов: документ отвечает, что такой ноты не сыграть, а которая из пачки и чем плоха, говорят здесь.
use crate::{
    fault::Fault,
    reasons,
    wire::{Wire, knobs::check_values, music::PatternMoment},
};
use document::model::{
    ids::NoteId,
    instrument::Instrument,
    pattern::{Note, Pattern, is_length, shortest_length_like},
    performance::Hits,
    project::{InstrumentEdit, InstrumentPlace, NewPlay, NoteEdit, PatternEdit},
};
use protocol::RefusalCode;
use sound::{Anchor, Beat, ProjectTime};
use std::collections::BTreeMap;

fn out_of_range(reason: &'static str) -> Fault {
    Fault::with_code(RefusalCode::OutOfRange, reason)
}

fn is_positive(anchor: Anchor) -> bool {
    match anchor {
        Anchor::Beat(beat) => beat > Beat::ZERO,
        Anchor::Time(time) => time > ProjectTime::ZERO,
    }
}

/// Ноль на тех же часах, что и `anchor`.
const fn start_like(anchor: Anchor) -> Anchor {
    match anchor {
        Anchor::Beat(_) => Anchor::Beat(Beat::ZERO),
        Anchor::Time(_) => Anchor::Time(ProjectTime::ZERO),
    }
}

fn check_note(note: &Note) -> Result<(), Fault> {
    let rejected = |field: &str, least: f32, most: f32| {
        let fault = out_of_range(reasons::NOTE_REJECTED);
        Err(fault.with("least", least).with("most", most).inside(field))
    };
    if !(Note::LOWEST..=Note::HIGHEST).contains(&note.pitch) {
        return rejected("pitch", Note::LOWEST, Note::HIGHEST);
    }
    if !(0.0..=Note::STRONGEST).contains(&note.strength) {
        return rejected("strength", 0.0, Note::STRONGEST);
    }
    let start = start_like(note.from);
    if note.from != start && !is_positive(note.from) {
        let early = out_of_range(reasons::NOTE_REJECTED);
        let early = early.with("least", PatternMoment::write(&start).0);
        return Err(early.inside("from"));
    }
    if !is_positive(note.to) || !note.is_playable() {
        // Опоры разного рода друг с другом не сравнить: тогда предел — само начало паттерна.
        let limit = match (note.from, note.to) {
            (Anchor::Beat(_), Anchor::Beat(_)) | (Anchor::Time(_), Anchor::Time(_)) => note.from,
            _ => start_like(note.to),
        };
        let late = out_of_range(reasons::NOTE_REJECTED);
        let late = late.with("after", PatternMoment::write(&limit).0);
        return Err(late.inside("to"));
    }
    Ok(())
}

fn check_length(length: Anchor) -> Result<(), Fault> {
    if is_length(length) {
        return Ok(());
    }
    let shortest = PatternMoment::write(&shortest_length_like(length)).0;
    let wrong = out_of_range(reasons::PATTERN_LENGTH_WRONG).with("least", shortest);
    Err(wrong.inside("length"))
}

/// Удары, на которые ответить нельзя. Участвует ли клип в физике, скажет документ.
fn check_hits(hits: &Hits) -> Result<(), Fault> {
    let rejected = || Fault::with_code(RefusalCode::NotAllowedHere, reasons::HITS_REJECTED);
    if hits.of.is_empty() {
        let nobody = Fault::new(reasons::VALUE_WRONG_LENGTH).with("least", 1);
        return Err(nobody.inside("of"));
    }
    let is_pitch = |pitch: f32| (Note::LOWEST..=Note::HIGHEST).contains(&pitch);
    if !hits.pitch.is_none_or(is_pitch) {
        let far = rejected().with("least", Note::LOWEST);
        return Err(far.with("most", Note::HIGHEST).inside("pitch"));
    }
    if !is_positive(hits.length) {
        let limit = PatternMoment::write(&start_like(hits.length)).0;
        return Err(rejected().with("after", limit).inside("length"));
    }
    Ok(())
}

pub(super) fn check_new(new: &InstrumentPlace) -> Result<(), Fault> {
    let checked = match &new.plays {
        NewPlay::Notes { notes, length, .. } => {
            let length = length.map_or(Ok(()), check_length);
            let notes = length.and_then(|()| {
                let mut notes = notes.iter().enumerate();
                notes.try_for_each(|(index, note)| {
                    let checked = check_note(note);
                    checked.map_err(|fault| fault.at_item(index).inside("notes"))
                })
            });
            notes.map_err(|fault| fault.inside("notes"))
        }
        NewPlay::Hits(hits) => check_hits(hits).map_err(|fault| fault.inside("hits")),
    };
    checked.map_err(|fault| fault.inside("plays").inside("new"))
}

pub(super) fn check_answer(hits: &Hits) -> Result<(), Fault> {
    check_hits(hits).map_err(|fault| fault.inside("hits"))
}

pub(super) fn check_instrument(
    instrument: Option<&Instrument>,
    edit: &InstrumentEdit,
) -> Result<(), Fault> {
    match (instrument, edit) {
        (Some(known), InstrumentEdit::SetKnobs(values)) => {
            check_values(values, |knob| known.knob(knob))
        }
        _ => Ok(()),
    }
}

pub(super) fn check_pattern(pattern: Option<&Pattern>, edit: &PatternEdit) -> Result<(), Fault> {
    let edits = match edit {
        PatternEdit::Rename(_) => return Ok(()),
        PatternEdit::SetLength(length) => return check_length(*length),
        PatternEdit::Notes(edits) => edits,
    };
    // Пачка вправе менять одну ноту дважды: вторая правка видит итог первой.
    let mut changed: BTreeMap<NoteId, Note> = BTreeMap::new();
    let mut edits = edits.iter().enumerate();
    edits.try_for_each(|(index, edit)| {
        let checked = match edit {
            NoteEdit::Add { note, .. } => {
                check_note(note).map_err(|fault| fault.inside("note").inside("add"))
            }
            NoteEdit::Change { note, change } => {
                // Ноты, которой нет, не найдёт и документ.
                let stored = || Some(pattern?.note(*note)?.1);
                let known = changed.get(note).or_else(stored);
                known
                    .map(|known| change.applied_to(known))
                    .map_or(Ok(()), |now| {
                        let checked = check_note(&now);
                        changed.insert(*note, now);
                        checked.map_err(|fault| fault.inside("change").inside("change"))
                    })
            }
            NoteEdit::Remove(_) => Ok(()),
        };
        checked.map_err(|fault| fault.at_item(index).inside("notes"))
    })
}
