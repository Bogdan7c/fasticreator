//! Команды о физике клипа. Правило ключей то же, что у копий: у ручки с анимацией меняется ключ на курсоре, у
//! остальных — постоянное значение.
use super::{CommandError, DocumentChange, EditorCommand, style_edit::EditMoment};
use crate::model::{
    ids::{ClipId, MediaId},
    keyframe::KeyframeParameter,
    knowledge::Knowledge,
    mask::MaskVector,
    physics::{ForceKind, JointKind, MatterKind, Physics},
    project::{Clip, ClipSpec, EditOutcome, KnobTake, Project},
    shape::LineEnd,
    time::Time,
};
use effect_catalog::KnobValues;
use property::{Id, KnobValue};

#[derive(Debug, Clone, PartialEq)]
pub enum PhysicsEdit {
    Add(Box<Physics>),
    Remove,
    /// Новые постоянные значения ручек.
    Values(KnobValues),
    /// Другая сила.
    Force(ForceKind),
    /// Другое вещество: вода становится песком.
    Matter(MatterKind),
    /// Чью форму берёт вещество или кого наполняет. `None` — ничью.
    MatterObject(Option<ClipId>),
    /// Другой вид связи: шарнир становится мотором.
    Joint(JointKind),
    /// Зацепить конец линии за клип там, где его видно в этой точке кадра. `None` — отпустить.
    Grip {
        end: LineEnd,
        held: Option<(ClipId, MaskVector)>,
        seen_at: Time,
    },
    /// Что скрепляет шарнир. Пусто — то, что под ним.
    Fasten {
        held: [Option<ClipId>; 2],
        seen_at: Time,
    },
    /// Назвать этот клип в «Collides with» или вычеркнуть его.
    ToggleName(ClipId),
    /// Что звучит при ударе. `None` — ничего.
    Sound(Option<MediaId>),
    /// Что вылетает от ударов: клип с частицами. `None` — ничего.
    Release(Option<Box<ClipSpec>>),
    /// Падение ложится ключами: с какого момента клипа и какими были ручки на каждом кадре.
    TurnIntoKeys {
        from: Time,
        takes: Vec<KnobTake>,
    },
    /// Ключи падения уходят, и клип снова падает сам.
    BackToPhysics,
}

pub(super) fn run(
    document: &mut Project,
    clip: ClipId,
    edit: PhysicsEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    let outcome = match edit {
        PhysicsEdit::Add(physics) => document.set_clip_physics(clip, Some(*physics)),
        PhysicsEdit::Remove => document.set_clip_physics(clip, None),
        PhysicsEdit::Values(values) => document.set_physics_values(clip, &values),
        PhysicsEdit::Force(force) => document.set_force_kind(clip, force),
        PhysicsEdit::Matter(kind) => document.set_matter_kind(clip, kind),
        PhysicsEdit::MatterObject(object) => document.set_matter_object(clip, object),
        PhysicsEdit::Joint(joint) => document.set_joint_kind(clip, joint),
        PhysicsEdit::Grip { end, held, seen_at } => {
            document.set_grip(clip, end, held, seen_at, knowledge)
        }
        PhysicsEdit::Fasten { held, seen_at } => {
            document.fasten_joint(clip, held, seen_at, knowledge)
        }
        PhysicsEdit::ToggleName(other) => document.toggle_physics_name(clip, other),
        PhysicsEdit::TurnIntoKeys { from, takes } => {
            document.turn_fall_into_keys(clip, from, &takes)
        }
        PhysicsEdit::Release(particles) => {
            document.release_at_hits(clip, particles.map(|spec| *spec), knowledge)
        }
        PhysicsEdit::BackToPhysics => document.bring_fall_back(clip),
        PhysicsEdit::Sound(sound) => document.set_hit_sound(clip, sound),
    };
    match outcome.map_err(CommandError::Clip)? {
        EditOutcome::Changed => Ok(DocumentChange::ClipPhysicsChanged { clip }),
        EditOutcome::Unchanged => Ok(DocumentChange::Unchanged),
    }
}

/// Команда, после которой ручка физики на курсоре стоит так, как просят. `None` — она так и стоит.
pub fn command_for_physics(
    clip: &Clip,
    key: Id,
    wanted: &KnobValue,
    moment: EditMoment,
) -> Option<EditorCommand> {
    let physics = clip.physics()?;
    let parameter = KeyframeParameter::Physics(key);
    let accepted = crate::model::physics::PhysicsKnob::described(key)?.accepted(wanted)?;
    let own = clip.own_for_shown(parameter, accepted, moment.at())?;
    if clip.keyframe_track(parameter).is_some() {
        return Some(moment.key(clip, parameter, own));
    }
    let is_new = physics.constant(key) != Some(own.clone());
    is_new.then(|| EditorCommand::EditPhysics {
        clip: clip.id(),
        edit: PhysicsEdit::Values(KnobValues::from([(key, own)])),
    })
}
