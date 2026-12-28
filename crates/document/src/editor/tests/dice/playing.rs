//! Случайные правки музыки: инструменты, ноты, удары, темп.
use super::{
    super::music::{id, note, place},
    *,
};
use crate::model::{
    ids::NoteId,
    instrument::InstrumentKind,
    music::{Bpm, Key, Scale},
    performance::{Hits, Performance, Repeats},
    project::{
        InstrumentEdit, MusicEdit, NewPlay, NoteChange, NoteEdit, PatternEdit, PerformanceEdit,
    },
};

/// Как часто выпадает музыка среди остальных правок. Чаще нельзя: инструмент и паттерн общие, и трое, которые правят только их,
/// спорили бы в каждом прогоне.
pub(super) const SIDES: usize = 8;
/// Сколько видов правок здесь есть.
const KINDS: usize = 16;

fn random_kind(dice: &mut Dice) -> Option<InstrumentKind> {
    dice.pick(&["pad", "bell", "bass", "drum", "wind"])
        .map(InstrumentKind::ours)
}

pub(super) fn random_playing(dice: &mut Dice, seen: &Project) -> Option<EditorCommand> {
    let players = clips_where(seen, |clip| clip.performance().is_some());
    let bodies = clips_where(seen, |clip| clip.physics().is_some());
    let side = dice.roll(KINDS);
    let Some(clip) = dice.pick(&players).filter(|_| side > 1) else {
        let kind = random_kind(dice)?;
        let timeline = TimeRange::new(dice.moment(5.0), seconds(8.0)).ok()?;
        let plays = NewPlay::Notes {
            notes: vec![note(0, 60.0), note(2, 67.0)],
            length: None,
            repeats: Repeats::Round,
        };
        return Some(place(&kind.name, timeline, plays));
    };
    let performance = seen.clip(clip)?.performance()?;
    let instrument = performance.instrument();
    Some(match side {
        0..=6 => random_note(dice, seen, performance)?,
        7 | 8 => {
            let knob = dice.pick(performance.found()?.knobs())?;
            let value = knob.accepted(&(dice.between(0.0, 100.0) as f32).into())?;
            let knob = knob.id();
            EditorCommand::EditInstrument {
                instrument,
                edit: InstrumentEdit::SetKnobs([(knob, value)].into()),
            }
        }
        9 => EditorCommand::EditInstrument {
            instrument,
            edit: InstrumentEdit::BecomeKind(random_kind(dice)?),
        },
        10 | 11 => EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Instrument(id("level")),
            at: dice.moment(4.0),
            value: (dice.between(0.0, 100.0) as f32).into(),
        },
        12 => EditorCommand::EditPerformance {
            clip,
            edit: PerformanceEdit::PlayHits(Hits::of(vec![dice.pick(&bodies)?])),
        },
        13 => EditorCommand::EditPerformance {
            clip,
            edit: PerformanceEdit::PlayNotes,
        },
        14 => EditorCommand::EditPerformance {
            clip,
            edit: PerformanceEdit::SetRepeats(dice.pick(&[Repeats::Once, Repeats::Round])?),
        },
        _ => EditorCommand::EditMusic(match dice.roll(2) {
            0 => MusicEdit::Tempo(Bpm::new(dice.between(60.0, 180.0).round())?),
            _ => MusicEdit::Key(Key::new(
                dice.roll(12) as u8,
                Scale::READY[dice.roll(8)].scale,
            )?),
        }),
    })
}

fn random_note(
    dice: &mut Dice,
    seen: &Project,
    performance: &Performance,
) -> Option<EditorCommand> {
    let (pattern, _) = performance.pattern()?;
    let notes = seen.patterns().get(pattern)?.notes().map(|(_, id, _)| id);
    let known: Vec<NoteId> = notes.collect();
    let pitch = 48.0 + dice.roll(24) as f32;
    let own = dice.pick(&known);
    let edit = match (dice.roll(3), own) {
        (0, Some(own)) => NoteEdit::Remove(own),
        (1, Some(own)) => NoteEdit::Change {
            note: own,
            change: NoteChange {
                pitch: Some(pitch),
                ..NoteChange::default()
            },
        },
        _ => NoteEdit::Add {
            // У паттерна появляется и партия второго инструмента.
            instrument: match dice.roll(3) {
                0 => {
                    let known = seen.instruments().iter().map(|(id, _)| id);
                    dice.pick(&known.collect::<Vec<_>>())
                }
                _ => Some(performance.instrument()),
            },
            note: note(dice.roll(16) as i64, pitch),
        },
    };
    let edit = PatternEdit::Notes(vec![edit]);
    Some(EditorCommand::EditPattern { pattern, edit })
}
