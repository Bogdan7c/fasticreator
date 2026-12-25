//! Случайные ручки наружу: список графики и то, что поменяли её копии.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
        media::MediaKind,
        outside::{OutsideValue, OutsideWhat, Socket},
        project::{Clip, OutsideEdit, OutsideListEdit, SequenceId},
    },
};
use property::{Id, KnobValue};

/// Правит список случайной графики или значения случайной копии. Отказ — тоже ответ.
pub(super) fn edit_outside(window: &mut Window, dice: &mut Dice) -> String {
    let command = if dice.roll(3) == 0 {
        list_step(window, dice)
    } else {
        copy_step(window, dice)
    };
    let Some(command) = command else {
        return "outside: nothing".to_owned();
    };
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}

/// Вынести ручку, убрать, переименовать или переставить.
fn list_step(window: &mut Window, dice: &mut Dice) -> Option<EditorCommand> {
    let document = window.app().document();
    let compounds: Vec<_> = document.compounds().iter().map(|it| it.id()).collect();
    let compound = *compounds.get(dice.roll(compounds.len().max(1)))?;
    let inside = document.montage(SequenceId::Compound(compound))?;
    let clips = inside.tracks().iter().flat_map(|track| track.clips());
    let clips: Vec<ClipId> = clips.map(Clip::id).collect();
    let listed: Vec<Id> = document
        .outside_list(compound)
        .iter()
        .map(|it| it.id)
        .collect();
    let edit = if listed.is_empty() || dice.roll(2) == 0 {
        OutsideListEdit::Show(Socket {
            clip: *clips.get(dice.roll(clips.len().max(1)))?,
            what: dice.pick(&[
                OutsideWhat::Words,
                OutsideWhat::Picture,
                OutsideWhat::Knob(StyleParameter::Opacity.into()),
                OutsideWhat::Knob(StyleParameter::Scale.into()),
                OutsideWhat::Knob(KeyframeParameter::Position),
            ]),
        })
    } else {
        let id = dice.pick(&listed);
        match dice.roll(3) {
            0 => OutsideListEdit::Hide(id),
            1 => OutsideListEdit::Rename {
                id,
                name: dice.pick(&["", "Name", "Name", "Role"]).to_owned(),
            },
            _ => OutsideListEdit::Move {
                id,
                before: dice.roll(listed.len() + 1),
            },
        }
    };
    Some(EditorCommand::EditOutsideList { compound, edit })
}

/// Поменять у копии значение, поставить ему ключ или вернуть всё как было.
fn copy_step(window: &mut Window, dice: &mut Dice) -> Option<EditorCommand> {
    let document = window.app().document();
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let copies: Vec<&Clip> = clips
        .filter(|clip| clip.outside().is_some_and(|it| !it.face().is_empty()))
        .collect();
    let copy = *copies.get(dice.roll(copies.len().max(1)))?;
    let outside = copy.outside()?;
    let known = &outside.face()[dice.roll(outside.face().len())];
    let id = known.id;
    let files = document.media_sources().iter();
    let files = files.filter(|source| source.streams().has(MediaKind::Video));
    let files: Vec<_> = files.map(|source| source.id()).collect();
    let value = match &known.home {
        OutsideValue::Words(_) => {
            OutsideValue::Words(dice.pick(&["", "Anna", "A much longer name"]).to_owned())
        }
        OutsideValue::Picture(_) => {
            OutsideValue::Picture(*files.get(dice.roll(files.len().max(1)))?)
        }
        OutsideValue::Knob(home) => OutsideValue::Knob(match home {
            KnobValue::Number(_) => KnobValue::Number(dice.between(0.0, 100.0)),
            KnobValue::Color(_) => KnobValue::Color([dice.between(0.0, 1.0), 0.4, 0.2, 1.0]),
            other => other.clone(),
        }),
    };
    Some(match (dice.roll(6), value) {
        (0, _) => EditorCommand::EditOutside {
            clip: copy.id(),
            edit: OutsideEdit::Reset(id),
        },
        (1, _) => EditorCommand::EditOutside {
            clip: copy.id(),
            edit: OutsideEdit::ResetAll,
        },
        (2 | 3, OutsideValue::Knob(value)) => EditorCommand::SetClipKeyframe {
            clip: copy.id(),
            parameter: KeyframeParameter::Outside(id),
            at: seconds(f64::from(dice.between(0.0, 2.0))),
            value,
        },
        (_, value) => EditorCommand::EditOutside {
            clip: copy.id(),
            edit: OutsideEdit::Put(vec![(id, value)]),
        },
    })
}
