//! Команды о частицах клипа. Правило ключей то же, что у копий и фигур: у ручки с анимацией меняется ключ на
//! курсоре, у остальных — постоянное значение.
use super::{CommandError, DocumentChange, EditorCommand, style_edit::EditMoment};
use crate::model::{
    ids::{ClipId, MediaId},
    keyframe::KeyframeParameter,
    mask::MaskVector,
    project::{Clip, EditOutcome, Project},
    simulation::{ForceNumber, ForcePush, MeetingKind},
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

#[derive(Debug, Clone, PartialEq)]
pub enum ParticlesEdit {
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Частицы летят с этого клипа.
    Source(ClipId),
    /// Частицы встречаются с этим клипом. `None` — больше ни с кем.
    Meeting {
        kind: MeetingKind,
        object: Option<ClipId>,
    },
    /// Каждая частица — картинка этого файла.
    Media(MediaId),
    /// Каждая частица — картинка этого клипа.
    Clip(ClipId),
    /// Сила с такой серединой и радиусом, в точках клипа.
    AddForce {
        push: ForcePush,
        place: MaskVector,
        radius: f32,
    },
    RemoveForce(ForceNumber),
}

pub(super) fn run(
    document: &mut Project,
    clip: ClipId,
    edit: ParticlesEdit,
) -> Result<DocumentChange, CommandError> {
    let outcome = match edit {
        ParticlesEdit::Values(values) => document.set_simulation_values(clip, &values),
        ParticlesEdit::Source(source) => document.set_particle_source(clip, source),
        ParticlesEdit::Meeting { kind, object } => {
            document.set_particle_meeting(clip, kind, object)
        }
        ParticlesEdit::Media(media) => document.set_particle_media(clip, media),
        ParticlesEdit::Clip(picture) => document.set_particle_clip(clip, picture),
        ParticlesEdit::AddForce {
            push,
            place,
            radius,
        } => {
            let added = document.add_particle_force(clip, push, (place, radius));
            let force = added.map_err(CommandError::Clip)?;
            return Ok(DocumentChange::ForceAdded { clip, force });
        }
        ParticlesEdit::RemoveForce(force) => document.remove_particle_force(clip, force),
    };
    match outcome.map_err(CommandError::Clip)? {
        EditOutcome::Changed => Ok(DocumentChange::ClipParticlesChanged { clip }),
        EditOutcome::Unchanged => Ok(DocumentChange::Unchanged),
    }
}

/// Команда, после которой ручка частиц на курсоре стоит так, как просят. `None` — она так и стоит.
pub fn command_for_particles(
    clip: &Clip,
    key: Id,
    wanted: &KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let simulation = clip.simulation()?;
    let parameter = KeyframeParameter::Simulation(key);
    let accepted = simulation.knob(key)?.accepted(wanted)?;
    let own = clip.own_for_shown(parameter, accepted, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = simulation.constant(key) != Some(own.clone());
    is_new.then(|| EditorCommand::EditParticles {
        clip: clip.id(),
        edit: ParticlesEdit::Values(KnobValues::from([(key, own)])),
    })
}
