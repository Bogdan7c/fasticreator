//! Команды о копиях клипа. Правило ключей то же, что у фигур и булавок: у ручки с анимацией меняется ключ
//! на курсоре, у остальных — постоянное значение.
use super::{CommandError, DocumentChange, EditorCommand, style_edit::EditMoment};
use crate::model::{
    copies::{Copies, ZoneNumber},
    ids::ClipId,
    keyframe::KeyframeParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    project::{Clip, EditOutcome, Project},
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

#[derive(Debug, Clone, PartialEq)]
pub enum CopiesEdit {
    /// Повторить клип: с такими ручками копии появятся.
    Add(Box<Copies>),
    /// Клип снова один.
    Remove,
    /// Поставить копии по фигуре этого клипа.
    Guide(ClipId),
    /// Зона с такой серединой и радиусом, в точках клипа.
    AddZone {
        place: MaskVector,
        radius: f32,
    },
    RemoveZone(ZoneNumber),
    /// Новые постоянные значения ручек.
    Values(KnobValues),
}

pub(super) fn run(
    document: &mut Project,
    clip: ClipId,
    edit: CopiesEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let outcome = match edit {
        CopiesEdit::Add(copies) => document.set_clip_copies(clip, Some(*copies)),
        CopiesEdit::Remove => document.set_clip_copies(clip, None),
        CopiesEdit::Guide(guide) => document.set_copies_guide(clip, guide, knowledge),
        CopiesEdit::AddZone { place, radius } => {
            let added = document.add_copies_zone(clip, place, radius);
            let zone = added.map_err(CommandError::Clip)?;
            return Ok(DocumentChange::ZoneAdded { clip, zone });
        }
        CopiesEdit::RemoveZone(zone) => document.remove_copies_zone(clip, zone),
        CopiesEdit::Values(values) => document.set_copies_values(clip, &values, knowledge),
    };
    match outcome.map_err(CommandError::Clip)? {
        EditOutcome::Changed => Ok(DocumentChange::ClipCopiesChanged { clip }),
        EditOutcome::Unchanged => Ok(DocumentChange::Unchanged),
    }
}

/// Команда, после которой ручка копий на курсоре стоит так, как просят. `None` — она так и стоит.
pub fn command_for_copies(
    clip: &Clip,
    key: Id,
    wanted: &KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let copies = clip.copies()?;
    let parameter = KeyframeParameter::Copies(key);
    let accepted = copies.knob(key)?.accepted(wanted)?;
    let own = clip.own_for_shown(parameter, accepted, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = copies.constant(key) != Some(own.clone());
    is_new.then(|| EditorCommand::EditCopies {
        clip: clip.id(),
        edit: CopiesEdit::Values(KnobValues::from([(key, own)])),
    })
}
