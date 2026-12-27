//! Как правка ручек фигуры в инспекторе и в кадре становится командами. Правило ключей то же, что у
//! титров и эффектов: у ручки с анимацией меняется ключ на курсоре, у остальных — постоянное значение.
use super::{EditorCommand, style_edit::EditMoment};
use crate::model::{
    keyframe::KeyframeParameter,
    outside::OutsideValue,
    project::{Clip, OutsideEdit},
    shape::ShapeEdit,
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

/// Команды, после которых ручки фигуры на курсоре стоят так, как просят.
pub fn commands_for_shape_knobs(
    clip: &Clip,
    values: &[(Id, KnobValue)],
    moment: EditMoment,
) -> Vec<EditorCommand> {
    let Some(shape) = clip.shape() else {
        return Vec::new();
    };
    let mut constant = KnobValues::new();
    let mut commands = Vec::new();
    for (key, wanted) in values {
        let parameter = KeyframeParameter::Shape(*key);
        let accepted = shape.knob(*key).and_then(|knob| knob.accepted(wanted));
        let own = accepted.and_then(|value| clip.own_for_shown(parameter, value, moment.at()));
        let Some(own) = own else {
            continue;
        };
        if clip.keyframe_track(parameter).is_some() {
            commands.push(moment.key(clip, parameter, own));
        } else if shape.constant(*key) != Some(&own) {
            constant.insert(*key, own);
        }
    }
    if !constant.is_empty() {
        // Постоянное значение размера двигает и точку вращения, поэтому оно идёт первым.
        let edit = ShapeEdit::Values(constant);
        commands.insert(
            0,
            EditorCommand::EditClipShape {
                clip: clip.id(),
                edit,
            },
        );
    }
    commands
}

/// Команда, после которой вынесенная ручка копии стоит на курсоре так, как просят. `None` — она так и стоит.
pub fn command_for_outside(
    clip: &Clip,
    knob: Id,
    value: KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let parameter = KeyframeParameter::Outside(knob);
    let own = clip.own_for_shown(parameter, value, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = clip.outside()?.constant(knob) != Some(own.clone());
    is_new.then(|| EditorCommand::EditOutside {
        clip: clip.id(),
        edit: OutsideEdit::Put(vec![(knob, OutsideValue::Knob(own))]),
    })
}

/// Команда, после которой цвет `paint` графики на курсоре стоит так, как просят. `None` — он так и стоит.
pub fn command_for_paint(
    clip: &Clip,
    paint: Id,
    color: KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let parameter = KeyframeParameter::Paint(paint);
    let own = clip.own_for_shown(parameter, color, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = clip.repaint()?.constant(paint) != Some(own.clone());
    is_new.then(|| EditorCommand::RepaintClip {
        clip: clip.id(),
        colors: KnobValues::from([(paint, own)]),
    })
}
