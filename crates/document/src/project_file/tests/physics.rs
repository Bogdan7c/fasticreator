//! Физика в файле: роли, ручки, ключи, названные соседи, звук удара и падение, которое уже лежит на ключах.
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        mask::MaskVector,
        media::{MediaSourceSpec, MediaStreams},
        physics::{ForceKind, JointKind, LinkKind, MatterKind, Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, Project, TrackKind},
        shape::{LineEnd, Shape, ShapeKind},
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
    project
        .release_at_hits(body, Some(sparks), &Knowledge::default())
        .unwrap();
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

/// Верёвка помнит, за что держится каждый её конец, шарнир — что он скрепил, а ткань и мягкое — свои роли.
#[test]
fn ties_come_back_with_what_they_hold() {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let of = |kind, role| ClipSpec::shape(Shape::new(kind), range).with_physics(Physics::new(role));
    let load = put(&mut project, of(ShapeKind::Star, PhysicsRole::Soft));
    let flag = put(&mut project, of(ShapeKind::Star, PhysicsRole::Cloth));
    for link in [LinkKind::Rope, LinkKind::Spring] {
        let tie = put(&mut project, of(ShapeKind::Line, PhysicsRole::Link(link)));
        for (end, held) in [(LineEnd::Start, flag), (LineEnd::Finish, load)] {
            let held = Some((held, MaskVector::new(12.5, -7.0)));
            project
                .set_grip(tie, end, held, Time::ZERO, &Knowledge::default())
                .unwrap();
        }
        let values = [
            (PhysicsKnob::Strands.id(), 6.0.into()),
            (PhysicsKnob::Breaks.id(), property::KnobValue::Flag(true)),
        ];
        project.set_physics_values(tie, &values.into()).unwrap();
    }
    for joint in [JointKind::Hinge, JointKind::Motor] {
        let joint = put(&mut project, ClipSpec::joint(joint, range));
        let held = [Some(load), Some(flag)];
        project
            .fasten_joint(joint, held, Time::ZERO, &Knowledge::default())
            .unwrap();
    }
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
}

/// Вещество помнит, какое оно, чью форму берёт и все свои ручки.
#[test]
fn matter_comes_back_with_its_source_and_object() {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, seconds(6.0)).unwrap();
    let vessel = put(
        &mut project,
        ClipSpec::shape(Shape::new(ShapeKind::Star), range),
    );
    let frame = project.settings().frame_size();
    for kind in MatterKind::ALL {
        let own = put(&mut project, ClipSpec::matter(kind, frame, range));
        let fills = property::KnobValue::Choice(Id::new("fills").unwrap());
        let values = [
            (PhysicsKnob::ComesFrom.id(), fills),
            (PhysicsKnob::Density.id(), 3.0.into()),
            (
                PhysicsKnob::Tint.id(),
                property::KnobValue::Color([0.25, 0.5, 0.75, 1.0]),
            ),
        ];
        project.set_physics_values(own, &values.into()).unwrap();
        project.set_matter_object(own, Some(vessel)).unwrap();
    }
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
}
