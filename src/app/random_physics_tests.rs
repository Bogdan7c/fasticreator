//! Случайные правки физики: роли, силы, ручки, ключи, соседи, искры и возврат падения с ключей.
use super::super::editing_tests::{Window, seconds};
use super::{Dice, shapes::random_value};
use crate::{
    editor::{EditorAction, EditorCommand, PhysicsEdit},
    library::WorldPiece,
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        physics::{ForceKind, MatterKind, Physics, PhysicsKnob, PhysicsRole},
        project::ClipSpec,
        simulation::ParticlePreset,
    },
};

/// Правит физику случайного клипа, а пока её ни у кого нет, включает.
pub(super) fn edit_physics(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let clips: Vec<(ClipId, bool)> = clips
        .map(|clip| (clip.id(), clip.physics().is_some()))
        .collect();
    let frame = document.settings().frame_size();
    if dice.roll(6) == 0 {
        let pieces = [
            WorldPiece::FORCES.as_slice(),
            &WorldPiece::CONNECT,
            &WorldPiece::MATTER,
        ];
        let piece = dice.pick(&pieces.concat());
        window.app().create_world_piece(piece);
        window.settle();
        return format!("world {piece:?}");
    }
    let bodies: Vec<ClipId> = clips.iter().filter(|own| own.1).map(|own| own.0).collect();
    if clips.is_empty() {
        return "no clips for physics".to_owned();
    }
    let any = clips[dice.roll(clips.len())].0;
    let edit = |clip, edit| EditorCommand::EditPhysics { clip, edit };
    let command = if bodies.is_empty() || dice.roll(5) == 0 {
        // Отказ — тоже исход: у звука и слоя тела нет.
        let role = dice.pick(&[
            PhysicsRole::Solid,
            PhysicsRole::Obstacle,
            PhysicsRole::Inside,
        ]);
        edit(any, PhysicsEdit::Add(Box::new(Physics::new(role))))
    } else {
        let clip = bodies[dice.roll(bodies.len())];
        let knob = &PhysicsKnob::all()[dice.roll(PhysicsKnob::all().len())];
        match dice.roll(12) {
            0 => edit(clip, PhysicsEdit::Remove),
            1 => edit(clip, PhysicsEdit::ToggleName(any)),
            2 => edit(clip, PhysicsEdit::Force(dice.pick(&ForceKind::ALL))),
            3 => {
                let presets: Vec<_> = ParticlePreset::for_hits().collect();
                let preset = presets[dice.roll(presets.len())];
                let range = window.app().document().clip(clip).unwrap().timeline();
                let own = preset.at_hits_of(clip, frame);
                let own = ClipSpec::simulation(preset.name(), own, range);
                let own = (dice.roll(3) > 0).then(|| Box::new(own));
                edit(clip, PhysicsEdit::Release(own))
            }
            4 => edit(
                clip,
                PhysicsEdit::TurnIntoKeys {
                    from: seconds(f64::from(dice.between(0.0, 2.0))),
                    takes: Vec::new(),
                },
            ),
            5 => edit(clip, PhysicsEdit::BackToPhysics),
            // Отказ — тоже исход: телу вещества не поменять, а само вещество чужой формой не станет.
            10 => edit(clip, PhysicsEdit::Matter(dice.pick(&MatterKind::ALL))),
            11 => edit(clip, PhysicsEdit::MatterObject(Some(any))),
            6 => EditorCommand::SetClipKeyframe {
                clip,
                parameter: KeyframeParameter::Physics(knob.id()),
                at: seconds(f64::from(dice.between(0.0, 3.0))),
                value: random_value(knob, dice),
            },
            _ => edit(
                clip,
                PhysicsEdit::Values([(knob.id(), random_value(knob, dice))].into()),
            ),
        }
    };
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}
