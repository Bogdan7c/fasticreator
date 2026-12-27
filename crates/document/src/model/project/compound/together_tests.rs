use super::*;
use crate::model::{
    ids::ClipId,
    physics::Physics,
    project::{ClipSpec, LinkPolicy, Project, SequenceId, TrackKind},
    shape::{Shape, ShapeKind},
    time::{Time, TimeRange},
};

/// Детали второй копии названы не проектом: новый клип рядом и его отмена не меняют их имён, и посчитанная для них физика
/// остаётся годной.
#[test]
fn parts_of_a_second_copy_keep_their_names() {
    let knowledge = Knowledge::default();
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let star = || ClipSpec::shape(Shape::new(ShapeKind::Star), range);
    let track = project.add_track(TrackKind::Text, "");
    let part = project.add_clip(track, star()).unwrap();
    let links = LinkPolicy::PreserveLinks;
    let folded = project.fold_into_compound(&[part], links, &knowledge);
    let graphic = folded.unwrap().clips[0];
    let inside = Some(Physics::new(PhysicsRole::Inside));
    project.set_clip_physics(graphic, inside).unwrap();
    let copied = project.copy_clip_fragment(&[graphic]).unwrap();
    project
        .paste_clip_fragment(&copied, range.start(), links)
        .unwrap();

    let names = |project: &Project| -> Vec<Vec<ClipId>> {
        let montage = project.montage(SequenceId::Root).unwrap();
        let joined = project.joined_in(&montage, &knowledge);
        let parts = |one: &Joined| {
            one.tracks
                .iter()
                .flat_map(Track::clips)
                .map(Clip::id)
                .collect()
        };
        joined.iter().map(parts).collect()
    };
    let before = names(&project);
    assert_eq!(before.len(), 2);
    assert_ne!(before[0], before[1], "у каждой копии свои детали");
    assert!(before.iter().any(|parts| parts == &[part]));
    let track = project.add_track(TrackKind::Text, "");
    project.add_clip(track, star()).unwrap();
    assert_eq!(names(&project), before);
}
