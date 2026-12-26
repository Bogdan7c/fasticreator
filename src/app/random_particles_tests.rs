//! Случайные правки частиц: наборы, ручки, ключи, силы, источник и картинка.
use super::super::editing_tests::{Window, seconds};
use super::{Dice, shapes::random_value};
use crate::{
    editor::{EditorAction, EditorCommand, ParticlesEdit},
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        project::Clip,
        simulation::{ForcePush, MeetingKind, ParticleKnob, ParticlePreset},
    },
};

/// Правит случайные частицы монтажа, а пока их нет, насыпает первые.
pub(super) fn edit_particles(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let (clouds, others): (Vec<&Clip>, Vec<&Clip>) =
        clips.partition(|clip| clip.simulation().is_some());
    let ids = |clips: Vec<&Clip>| clips.into_iter().map(Clip::id).collect::<Vec<ClipId>>();
    let (clouds, others) = (ids(clouds), ids(others));
    if clouds.is_empty() || dice.roll(6) == 0 {
        let presets = ParticlePreset::all();
        let preset = &presets[dice.roll(presets.len())];
        window.app().create_particles(preset.id());
        window.settle();
        return format!("particles {}", preset.name());
    }
    let clip = clouds[dice.roll(clouds.len())];
    let simulation = window.app().document().clip(clip).unwrap();
    let simulation = simulation.simulation().unwrap();
    let forces: Vec<_> = simulation.forces().collect();
    let knob = &ParticleKnob::all()[dice.roll(ParticleKnob::all().len())];
    let edit = |edit| EditorCommand::EditParticles { clip, edit };
    let other = (!others.is_empty()).then(|| others[dice.roll(others.len())]);
    let command = match (dice.roll(10), other, forces.first()) {
        (0, ..) => edit(ParticlesEdit::AddForce {
            push: dice.pick(&ForcePush::ALL),
            place: MaskVector::new(dice.between(-900.0, 900.0), dice.between(-500.0, 500.0)),
            radius: dice.between(1.0, 900.0),
        }),
        (1, _, Some(force)) => edit(ParticlesEdit::RemoveForce(*force)),
        // Отказ — тоже исход: не всякий клип годится в источники.
        (2, Some(other), _) => edit(ParticlesEdit::Source(other)),
        (3, Some(other), _) => edit(ParticlesEdit::Clip(other)),
        (8 | 9, other, _) => edit(ParticlesEdit::Meeting {
            kind: dice.pick(&MeetingKind::BOTH),
            object: other.filter(|_| dice.roll(4) > 0),
        }),
        (4 | 5, ..) => EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Simulation(knob.id()),
            at: seconds(f64::from(dice.between(0.0, 3.0))),
            value: random_value(knob, dice),
        },
        _ => edit(ParticlesEdit::Values(
            [(knob.id(), random_value(knob, dice))].into(),
        )),
    };
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}
