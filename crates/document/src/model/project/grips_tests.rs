//! За что держатся концы верёвки и шарниры.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::{
    physics::{LinkKind, Physics},
    project::{ClipSpec, GapPolicy, LinkPolicy, TrackKind},
    shape::{Shape, ShapeKind},
    time::TimeRange,
};

fn range() -> TimeRange {
    TimeRange::new(Time::ZERO, Time::try_from_secs_f64(5.0).unwrap()).unwrap()
}

fn put(project: &mut Project, spec: ClipSpec, place: [f32; 2]) -> ClipId {
    let track = project.add_track(TrackKind::Text, "T");
    let clip = project.add_clip(track, spec).unwrap();
    let mut style = project.clip(clip).unwrap().style().clone();
    (style.pos_x, style.pos_y) = (place[0], place[1]);
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    clip
}

fn shape(role: PhysicsRole, kind: ShapeKind) -> ClipSpec {
    ClipSpec::shape(Shape::new(kind), range()).with_physics(Physics::new(role))
}

fn grips(project: &Project, clip: ClipId) -> [Option<Grip>; 2] {
    project
        .clip(clip)
        .unwrap()
        .physics()
        .unwrap()
        .grips()
        .clone()
}

/// Держатся за точку самого предмета, а не кадра: предмет подвинули — и точка с ним. Отпущенный конец остаётся на месте.
#[test]
fn an_end_holds_a_point_of_the_object() {
    let mut project = Project::new(Default::default());
    let load = put(
        &mut project,
        shape(PhysicsRole::Solid, ShapeKind::Rectangle),
        [100.0, 50.0],
    );
    let rope = shape(PhysicsRole::Link(LinkKind::Rope), ShapeKind::Line);
    let rope = put(&mut project, rope, [0.0; 2]);
    let held = Some((load, MaskVector::new(130.0, 40.0)));
    let end = LineEnd::Finish;
    assert!(
        project
            .set_grip(rope, end, held, Time::ZERO, &Knowledge::default())
            .unwrap()
            == EditOutcome::Changed
    );
    let again = project
        .set_grip(rope, end, held, Time::ZERO, &Knowledge::default())
        .unwrap();
    assert!(again == EditOutcome::Unchanged, "то же самое — не правка");
    let [start, finish] = grips(&project, rope);
    let finish = finish.unwrap();
    assert_eq!((start, finish.pieces), (None, vec![load]));
    assert!(finish.spot.minus(MaskVector::new(30.0, -10.0)).length() < 1e-3);

    let end_on_frame = |project: &Project| {
        let clip = project.clip(rope).unwrap();
        let sights = project.sights_of(rope, &Knowledge::default());
        let shift = clip.held_ends_at(Time::ZERO, &sights).shifts.ends[1];
        let own = clip.shape().unwrap().end_at(end, Time::ZERO).plus(shift);
        clip.posed_look_at(Time::ZERO, &sights).on_frame(own)
    };
    let before = end_on_frame(&project);
    project
        .set_grip(rope, end, None, Time::ZERO, &Knowledge::default())
        .unwrap();
    let after = end_on_frame(&project);
    assert!(after.minus(before).length() < 1e-2, "{before:?} {after:?}");
    assert_eq!(grips(&project, rope), [None, None]);
}

/// За самого себя, за пропавший клип и не верёвкой держаться нельзя, и отказ ничего не меняет.
#[test]
fn impossible_grips_are_refused() {
    let mut project = Project::new(Default::default());
    let load = put(
        &mut project,
        shape(PhysicsRole::Solid, ShapeKind::Rectangle),
        [0.0; 2],
    );
    let rope = shape(PhysicsRole::Link(LinkKind::Rope), ShapeKind::Line);
    let rope = put(&mut project, rope, [0.0; 2]);
    let gone = put(
        &mut project,
        shape(PhysicsRole::Solid, ShapeKind::Star),
        [0.0; 2],
    );
    project
        .delete_clips(
            &[gone],
            GapPolicy::Keep,
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let before = project.clone();
    let middle = MaskVector::ZERO;
    for (clip, held) in [
        (rope, Some((rope, middle))),
        (rope, Some((gone, middle))),
        (load, Some((rope, middle))),
    ] {
        assert!(
            project
                .set_grip(
                    clip,
                    LineEnd::Start,
                    held,
                    Time::ZERO,
                    &Knowledge::default()
                )
                .is_err()
        );
    }
    assert!(
        project
            .fasten_joint(rope, [Some(load), None], Time::ZERO, &Knowledge::default())
            .is_err()
    );
    assert!(project.set_joint_kind(rope, JointKind::Motor).is_err());
    assert_eq!(project, before);
}

/// Шарнир держит названные клипы за точку, где стоит сам, а его вид меняют вместе с именем — кроме данного человеком.
#[test]
fn a_joint_holds_what_it_was_told_and_changes_its_kind() {
    let mut project = Project::new(Default::default());
    let solid = || shape(PhysicsRole::Solid, ShapeKind::Rectangle);
    let wheel = put(&mut project, solid(), [0.0; 2]);
    let frame = put(&mut project, solid(), [40.0, 0.0]);
    let joint = put(
        &mut project,
        ClipSpec::joint(JointKind::Hinge, range()),
        [10.0, 20.0],
    );
    project
        .fasten_joint(
            joint,
            [Some(wheel), Some(frame)],
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let spots = grips(&project, joint).map(|grip| grip.unwrap().spot);
    assert!(spots[0].minus(MaskVector::new(10.0, 20.0)).length() < 1e-3);
    assert!(spots[1].minus(MaskVector::new(-30.0, 20.0)).length() < 1e-3);

    assert!(project.set_joint_kind(joint, JointKind::Motor).unwrap() == EditOutcome::Changed);
    let own = project.clip(joint).unwrap();
    assert_eq!((own.joint(), own.name()), (Some(JointKind::Motor), "Motor"));
    assert!(project.set_joint_kind(joint, JointKind::Motor).unwrap() == EditOutcome::Unchanged);
}
