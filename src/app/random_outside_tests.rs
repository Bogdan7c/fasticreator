//! Случайные ручки наружу: список графики и то, что поменяли её копии.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{CompoundEdit, EditorAction, EditorCommand},
    model::{
        ids::{ClipId, CompoundId},
        keyframe::{KeyframeParameter, StyleParameter},
        media::MediaKind,
        outside::{OutsideValue, OutsideWhat, Socket},
        project::{Clip, LookEdit, OutsideEdit, OutsideListEdit, SequenceId},
    },
};
use property::{Id, KnobKind, KnobValue};

/// Правит список случайной графики или значения случайной копии. Отказ — тоже ответ.
pub(super) fn edit_outside(window: &mut Window, dice: &mut Dice) -> String {
    let command = match dice.roll(6) {
        0 => list_step(window, dice),
        // Чтобы в виде появилось своё, шагов нужно несколько: завести его, войти и поправить клип.
        1..=3 => look_step(window, dice),
        _ => copy_step(window, dice),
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

/// Завести вид, открыть другой, переименовать, вернуть клип к первому или убрать вид.
fn look_step(window: &mut Window, dice: &mut Dice) -> Option<EditorCommand> {
    let document = window.app().document();
    let compounds: Vec<_> = document.compounds().iter().map(|it| it.id()).collect();
    let compound = *compounds.get(dice.roll(compounds.len().max(1)))?;
    let looks = document.compound(compound)?.looks();
    let looks: Vec<Id> = looks.iter().map(|look| look.id()).collect();
    if looks.is_empty() || looks.len() < 4 && dice.roll(3) == 0 {
        let like = looks.get(dice.roll(looks.len().max(1))).copied();
        let edit = LookEdit::Add { like };
        return Some(EditorCommand::Compound(CompoundEdit::Look {
            compound,
            edit,
        }));
    }
    let look = dice.pick(&looks);
    if dice.roll(3) > 0 {
        return edit_inside_look(window, dice, compound, look);
    }
    let inside = document.montage(SequenceId::Compound(compound))?;
    let clips = inside.tracks().iter().flat_map(|track| track.clips());
    let clips: Vec<ClipId> = clips.map(Clip::id).take(2).collect();
    let edit = match dice.roll(3) {
        0 => LookEdit::Remove(look),
        1 => LookEdit::Rename {
            look,
            name: dice.pick(&["", "Light", "Dark"]).to_owned(),
        },
        _ => LookEdit::Forget { look, clips },
    };
    Some(EditorCommand::Compound(CompoundEdit::Look {
        compound,
        edit,
    }))
}

/// Войти в графику, открыть вид и поправить в нём клип. Следующие случайные правки лягут туда же.
fn edit_inside_look(
    window: &mut Window,
    dice: &mut Dice,
    compound: CompoundId,
    look: Id,
) -> Option<EditorCommand> {
    window.app().open_sequence(SequenceId::Compound(compound));
    window.app().wear_look(Some(look));
    let tracks = window.app().document().tracks();
    let clips: Vec<&Clip> = tracks.iter().flat_map(|track| track.clips()).collect();
    let clip = *clips.get(dice.roll(clips.len().max(1)))?;
    let mut style = clip.style().clone();
    match dice.roll(3) {
        0 => style.opacity = dice.between(0.0, 100.0),
        1 => style.pos_x = dice.between(-200.0, 200.0),
        _ => {
            return Some(EditorCommand::SetClipKeyframe {
                clip: clip.id(),
                parameter: StyleParameter::Rotation.into(),
                at: seconds(f64::from(dice.between(0.0, 1.0))),
                value: KnobValue::Number(dice.between(-90.0, 90.0)),
            });
        }
    }
    let clip = clip.id();
    Some(EditorCommand::SetClipStyle { clip, style })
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
            KnobValue::Choice(_) => {
                let options = known.knob.as_ref().map(|knob| knob.kind());
                let Some(KnobKind::Choice(choice)) = options else {
                    return None;
                };
                let options = choice.options();
                KnobValue::Choice(options[dice.roll(options.len())].id)
            }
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
