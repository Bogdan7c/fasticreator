//! Команды о булавках и то, как в них превращается правка ручек. Правило ключей то же, что у фигур: у
//! ручки с анимацией меняется ключ на курсоре, у остальных — постоянное значение.
use super::{CommandError, DocumentChange, EditorCommand, style_edit::EditMoment};
use crate::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    mask::MaskVector,
    pins::PinNumber,
    project::{Clip, EditOutcome, Project},
    time::Time,
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

#[derive(Debug, Clone, PartialEq)]
pub enum PinEdit {
    /// Приколоть картинку в точке клипа `place`, какой её видно в момент `at`.
    Add {
        place: MaskVector,
        at: Time,
    },
    Remove(PinNumber),
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Вынуть все.
    Clear,
}

pub(super) fn run(
    document: &mut Project,
    clip: ClipId,
    edit: PinEdit,
) -> Result<DocumentChange, CommandError> {
    let outcome = match edit {
        PinEdit::Add { place, at } => {
            let added = document.add_pin(clip, place, at);
            let pin = added.map_err(CommandError::Clip)?;
            return Ok(DocumentChange::PinAdded { clip, pin });
        }
        PinEdit::Remove(pin) => document.remove_pin(clip, pin),
        PinEdit::Values(values) => document.set_pin_values(clip, &values),
        PinEdit::Clear => document.clear_pins(clip),
    };
    match outcome.map_err(CommandError::Clip)? {
        EditOutcome::Changed => Ok(DocumentChange::ClipPinsChanged { clip }),
        EditOutcome::Unchanged => Ok(DocumentChange::Unchanged),
    }
}

/// Команда, после которой ручка булавок на курсоре стоит так, как просят. `None` — она так и стоит.
pub fn command_for_pin(
    clip: &Clip,
    key: Id,
    wanted: &KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let pins = clip.pins()?;
    let parameter = KeyframeParameter::Pin(key);
    let accepted = pins.knob(key)?.accepted(wanted)?;
    let own = clip.own_for_shown(parameter, accepted, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = pins.constant(key) != Some(own.clone());
    is_new.then(|| EditorCommand::EditPins {
        clip: clip.id(),
        edit: PinEdit::Values(KnobValues::from([(key, own)])),
    })
}
