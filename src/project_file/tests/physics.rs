//! Физика в файле: роли, ручки, ключи, названные соседи, звук удара и падение, которое уже лежит на ключах.
use crate::{
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        media::{MediaSourceSpec, MediaStreams},
        physics::{ForceKind, Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, Project, TrackKind},
        shape::{Shape, ShapeKind},
        simulation::ParticlePreset,
        time::{Time, TimeRange},
    },
    project_file::{read::decode, write::encode},
};
use property::Id;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn put(project: &mut Project, spec: ClipSpec) -> ClipId {
    let track = project.add_track(TrackKind::Text, "");
    project.add_clip(track, spec).unwrap()
}

#[test]
fn physics_comes_back_as_it_was() {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let star =
        |role| ClipSpec::shape(Shape::new(ShapeKind::Star), range).with_physics(Physics::new(role));
    let body = put(&mut project, star(PhysicsRole::Solid));
    let shelf = put(&mut project, star(PhysicsRole::Obstacle));
    for force in ForceKind::ALL {
        put(&mut project, ClipSpec::force(force, range));
    }
    let streams = MediaStreams {
        video: false,
        audio: true,
    };
    let spec = MediaSourceSpec::new("hit.wav", streams, seconds(0.5)).with_path("/hit.wav");
    let sound = project.add_source(spec).unwrap();
    project.set_hit_sound(body, Some(sound)).unwrap();
    project.toggle_physics_name(body, shelf).unwrap();
    let bounce = PhysicsKnob::Bounce.id();
    let values = [(bounce, 70.0.into())];
    project.set_physics_values(body, &values.into()).unwrap();
    for (at, value) in [(0.0, 10.0), (2.0, 80.0)] {
        let knob = KeyframeParameter::Physics(bounce);
        project
            .set_clip_keyframe(body, knob, seconds(at), value)
            .unwrap();
    }
    let sparks = ParticlePreset::find(Id::new("sparks").unwrap()).unwrap();
    let sparks = sparks.at_hits_of(body, project.settings().frame_size());
    let sparks = ClipSpec::simulation("Sparks", sparks, range);
    project.release_at_hits(body, Some(sparks)).unwrap();
    // Падение второго уже на ключах.
    let baked = put(&mut project, star(PhysicsRole::Solid));
    project
        .turn_fall_into_keys(baked, seconds(1.0), &[])
        .unwrap();

    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    let own = restored.clip(baked).unwrap().physics().unwrap();
    assert_eq!(own.on_keys(), Some(seconds(1.0)));
}
