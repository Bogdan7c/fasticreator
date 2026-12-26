//! Случайные правки фигур: вид, рамка, ручки и ключи.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        project::{Clip, LaidArea},
        shape::{ShapeEdit, ShapeKind},
    },
};
use property::{Form, FormKnob, FormPoint, Knob, KnobKind, KnobValue};

/// Правит случайную фигуру монтажа, а пока их нет, рисует первую.
pub(super) fn edit_shape(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let shapes: Vec<ClipId> = clips
        .filter(|clip| clip.shape().is_some())
        .map(Clip::id)
        .collect();
    let kind = dice.pick(&ShapeKind::ALL);
    if shapes.is_empty() || dice.roll(6) == 0 {
        window.app().create_shape(kind);
        window.settle();
        return format!("shape {kind:?}");
    }
    let clip = shapes[dice.roll(shapes.len())];
    let shape = window.app().document().clip(clip).unwrap().shape().unwrap();
    let knobs = shape.kind().knobs();
    // Первая ручка — форма: ключи на ней встречаются чаще, чем выпали бы сами.
    let chosen = if dice.roll(4) == 0 {
        0
    } else {
        dice.roll(knobs.len())
    };
    let knob = &knobs[chosen];
    let edit = |edit| EditorCommand::EditClipShape { clip, edit };
    let command = match dice.roll(6) {
        0 => edit(ShapeEdit::Become(kind)),
        1 => edit(ShapeEdit::Reset),
        2 => EditorCommand::FrameClipShape {
            clip,
            area: LaidArea {
                center: MaskVector::new(dice.between(-900.0, 900.0), dice.between(-500.0, 500.0)),
                size: MaskVector::new(dice.between(0.0, 2500.0), dice.between(0.0, 1500.0)),
            },
            at: seconds(f64::from(dice.between(0.0, 8.0))),
        },
        3 | 4 => edit(ShapeEdit::Values(
            [(knob.id(), random_value(knob, dice))].into(),
        )),
        _ => EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Shape(knob.id()),
            at: seconds(f64::from(dice.between(0.0, 3.0))),
            value: random_value(knob, dice),
        },
    };
    let told = format!("{command:?}");
    let action = EditorAction::Command(command);
    window.app().apply_actions(vec![action]);
    window.settle();
    told
}

pub(super) fn random_value(knob: &Knob, dice: &mut Dice) -> KnobValue {
    match knob.kind() {
        KnobKind::Choice(choice) => {
            let options = choice.options();
            KnobValue::Choice(options[dice.roll(options.len())].id)
        }
        KnobKind::Flag { .. } => KnobValue::Flag(dice.roll(2) == 0),
        KnobKind::Form(FormKnob::Named(choice)) => {
            let options = choice.options();
            KnobValue::Form(Form::Named(options[dice.roll(options.len())].id))
        }
        KnobKind::Form(FormKnob::Drawn(_)) => {
            let points = (0..dice.roll(4) + 2).map(|_| FormPoint {
                at: [dice.between(-500.0, 500.0), dice.between(-300.0, 300.0)],
                after: [dice.between(-90.0, 90.0), dice.between(-90.0, 90.0)],
                ..FormPoint::default()
            });
            KnobValue::Form(Form::Drawn(points.collect()))
        }
        _ => {
            let (scale, shift) = (dice.between(0.0, 3.0), dice.between(-0.5, 0.5));
            knob.default().map(|part| part * scale + shift)
        }
    }
}
