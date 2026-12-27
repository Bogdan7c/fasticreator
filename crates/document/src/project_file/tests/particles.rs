//! Частицы в файле: ручки, ключи, силы, картинка и отрезанное начало возвращаются.
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
        project::{ClipContent, ClipSpec, MaskEdit, Project, TrackKind},
        shape::{Shape, ShapeKind},
        simulation::{
            ForceKnob, ForceNumber, ForcePush, MeetingKind, ParticleKnob, ParticlePreset,
        },
        time::{Time, TimeRange},
    },
    project_file::{read::decode, write::encode},
};
use property::KnobValue;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn poured() -> (Project, Vec<ClipId>) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let frame = project.settings().frame_size();
    let clips = ParticlePreset::all().iter().map(|preset| {
        let track = project.add_track(TrackKind::Text, "");
        let spec = ClipSpec::simulation(preset.name(), preset.simulation(frame), range);
        project.add_clip(track, spec).unwrap()
    });
    let clips = clips.collect();
    (project, clips)
}

#[test]
fn particles_come_back_as_they_were() {
    let (mut project, clips) = poured();
    let snow = clips[0];
    let track = project.add_track(TrackKind::Text, "");
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), range);
    let star = project.add_clip(track, star).unwrap();
    project.set_particle_source(snow, star).unwrap();
    project.set_particle_clip(clips[1], star).unwrap();
    for (kind, met) in [MeetingKind::LandsOn, MeetingKind::GoesBehind]
        .into_iter()
        .zip([Some(star), None])
    {
        project.set_particle_meeting(clips[2], kind, met).unwrap();
    }
    let silhouette = MaskEdit::Add {
        owner: MaskOwner::Silhouette,
        template: MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
    };
    project
        .edit_clip_mask(star, silhouette, &Knowledge::default())
        .unwrap();
    let place = (MaskVector::new(40.0, -10.0), 250.0);
    project
        .add_particle_force(snow, ForcePush::Blow, place)
        .unwrap();
    let strength = ForceKnob::Strength.id(ForceNumber::new(1).unwrap());
    for (knob, values) in [
        (ParticleKnob::Wind.id(), [0.0, 400.0]),
        (strength, [100.0, -50.0]),
    ] {
        for (at, value) in [1.0, 3.0].into_iter().zip(values) {
            let knob = KeyframeParameter::Simulation(knob);
            project
                .set_clip_keyframe(snow, knob, seconds(at), KnobValue::Number(value))
                .unwrap();
        }
    }
    // Разрез оставляет правой части ключи прошлого.
    let right = project.split_clip(snow, seconds(2.0)).unwrap();
    let own = project.clip(right).unwrap().simulation().unwrap();
    assert_eq!(own.past().spans().len(), 1);
    let read = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(read, project);
}

/// Набора, которого эта версия не знает, частицы не теряют: возвращаться им просто некуда.
#[test]
fn an_unknown_preset_keeps_its_particles() {
    let (project, clips) = poured();
    let file = encode(&project).unwrap();
    let text = String::from_utf8(file).unwrap();
    let text = text.replace("\"preset\":\"snow\"", "\"preset\":\"blizzard\"");
    let text = text.replace("\"preset\": \"snow\"", "\"preset\": \"blizzard\"");
    assert!(text.contains("blizzard"));
    let read = decode(text.as_bytes()).unwrap();
    let ClipContent::Simulation(own) = read.clip(clips[0]).unwrap().content() else {
        panic!("это частицы");
    };
    let known = project.clip(clips[0]).unwrap().simulation().unwrap();
    assert_eq!(own.values(), known.values());
}
