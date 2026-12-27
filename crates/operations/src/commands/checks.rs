//! Ручки, которые назвала команда, обязаны быть у клипа, который она правит.
//!
//! Документ чужую ручку молча пропускает: из окна она прийти не может. Клиенту со стороны молчание — ложное «готово».
use crate::{fault::Fault, reasons, wire::knobs::check_values};
use document::{
    editor::{CopiesEdit, EditorCommand as Command, ParticlesEdit, PhysicsEdit, PinEdit},
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        physics::PhysicsKnob,
        project::{Clip, Project},
        repaint::Repaint,
        shape::ShapeEdit,
    },
};
use property::KnobValue;

pub(super) fn check_knobs(command: &Command, project: &Project) -> Result<(), Fault> {
    // Нет самого клипа — об этом скажет документ.
    let known = |clip: &ClipId| project.clip(*clip);
    match command {
        Command::EditPins {
            clip,
            edit: PinEdit::Values(values),
        } => match known(clip).and_then(Clip::pins) {
            Some(pins) => check_values(values, |id| pins.knob(id)),
            None => Ok(()),
        },
        Command::EditCopies {
            clip,
            edit: CopiesEdit::Values(values),
        } => match known(clip).and_then(Clip::copies) {
            Some(copies) => check_values(values, |id| copies.knob(id)),
            None => Ok(()),
        },
        Command::EditParticles {
            clip,
            edit: ParticlesEdit::Values(values),
        } => match known(clip).and_then(Clip::simulation) {
            Some(particles) => check_values(values, |id| particles.knob(id)),
            None => Ok(()),
        },
        Command::EditClipShape {
            clip,
            edit: ShapeEdit::Values(values),
        } => match known(clip).and_then(Clip::shape) {
            Some(shape) => check_values(values, |id| shape.knob(id)),
            None => Ok(()),
        },
        Command::EditPhysics {
            edit: PhysicsEdit::Values(values),
            ..
        } => check_values(values, PhysicsKnob::described),
        Command::RepaintClip { colors, .. } => {
            let checked = check_values(colors, Repaint::knob);
            checked.map_err(|fault| fault.renamed("values", "colors"))
        }
        Command::SetClipKeyframe {
            clip,
            parameter,
            value,
            ..
        }
        | Command::StopClipAnimation {
            clip,
            parameter,
            value,
        } => known(clip).map_or(Ok(()), |clip| check_value(clip, *parameter, value)),
        _ => Ok(()),
    }
}

/// Значение ключа обязано быть того вида, какой у ручки.
fn check_value(clip: &Clip, parameter: KeyframeParameter, value: &KnobValue) -> Result<(), Fault> {
    // Ручки, которой у клипа нет, не найдёт и документ.
    let Some(knob) = clip.knob_of(parameter) else {
        return Ok(());
    };
    match knob.accepted(value) {
        Some(_) => Ok(()),
        None => Err(Fault::new(reasons::KNOB_VALUE_WRONG).inside("value")),
    }
}
