use super::*;
use crate::model::knowledge::Knowledge;
use crate::{
    model::{
        motion::{Edge, MotionKind},
        project::{ClipSpec, MotionEdit, TrackKind},
        settings::ProjectSettings,
        time::TimeRange,
    },
    test_support::{cut, transition},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn fade() -> EffectKind {
    transition("cross_dissolve")
}

/// Титры по четыре секунды подряд, а после последнего — пустое место.
fn titles(count: usize) -> (Project, Vec<ClipId>) {
    let mut project = Project::new(ProjectSettings::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let clips = (0..count).map(|index| {
        let start = index as f64 * 4.0;
        let range = TimeRange::new(seconds(start), seconds(start + 4.0)).unwrap();
        let spec = ClipSpec::text("Title", "Words", range);
        project.add_clip(track, spec).unwrap()
    });
    let clips = clips.collect();
    (project, clips)
}

fn joints(project: &Project) -> Vec<Joint> {
    project
        .transitions()
        .iter()
        .map(Transition::joint)
        .collect()
}

#[test]
fn a_click_prefers_a_cut_and_a_pointer_names_the_edge() {
    let (project, clips) = titles(3);
    let [first, second, third] = clips[..] else {
        unreachable!("три титра");
    };
    let chosen = |clips: &[ClipId], near| project.joint_for_selection(clips, seconds(near));
    assert_eq!(chosen(&[first], 0.0), Ok(cut(first, second)));
    assert_eq!(chosen(&[second], 7.0), Ok(cut(second, third)));
    assert_eq!(chosen(&[third, second], 0.0), Ok(cut(second, third)));
    assert_eq!(
        chosen(&[], 0.0),
        Err(ClipOpError::TransitionBoundaryInvalid)
    );
    assert_eq!(
        project.joint_at(first, seconds(1.0)),
        Ok(Joint::Entrance(first))
    );
    assert_eq!(
        project.joint_at(first, seconds(3.0)),
        Ok(cut(first, second))
    );
    assert_eq!(
        project.joint_at(third, seconds(11.0)),
        Ok(Joint::Exit(third))
    );

    let (alone, clips) = titles(1);
    let near = |at| alone.joint_for_selection(&clips, seconds(at));
    assert_eq!(near(0.5), Ok(Joint::Entrance(clips[0])));
    assert_eq!(near(3.5), Ok(Joint::Exit(clips[0])));
}

/// Переход из каталога на свободном краю — движение самого клипа.
fn join(edge: Edge) -> MotionEdit {
    MotionEdit::Add(MotionKind::Join {
        edge,
        duration: seconds(1.0),
        effect: fade(),
    })
}

#[test]
fn an_edge_is_not_a_place_for_a_transition() {
    let (mut project, clips) = titles(1);
    for joint in [Joint::Entrance(clips[0]), Joint::Exit(clips[0])] {
        let refused = project.add_transition(joint, seconds(1.0), fade());
        assert_eq!(refused, Err(ClipOpError::TransitionBoundaryInvalid));
    }
    assert!(joints(&project).is_empty());
}

#[test]
fn a_cut_takes_the_edges_that_met_on_it() {
    let (mut project, clips) = titles(2);
    project
        .edit_clip_motion(clips[0], join(Edge::Out), &Knowledge::default())
        .unwrap();
    project
        .edit_clip_motion(clips[1], join(Edge::In), &Knowledge::default())
        .unwrap();
    let joined = cut(clips[0], clips[1]);
    project
        .add_transition(joined, seconds(1.0), fade())
        .unwrap();
    assert_eq!(joints(&project), [joined]);
    for clip in &clips {
        assert!(project.clip(*clip).unwrap().motions().is_empty());
    }
    let refused = project.edit_clip_motion(clips[0], join(Edge::Out), &Knowledge::default());
    assert_eq!(refused, Err(ClipOpError::TransitionPlaceTaken));
    // Другой край свободен, а обычное появление с переходом на склейке уживается.
    project
        .edit_clip_motion(clips[0], join(Edge::In), &Knowledge::default())
        .unwrap();
}

#[test]
fn a_locked_track_is_refused() {
    let (mut project, clips) = titles(3);
    let joint = cut(clips[0], clips[1]);
    let id = project.add_transition(joint, seconds(1.0), fade()).unwrap();
    project.tracks_mut()[0].locked = true;
    let next = project.add_transition(cut(clips[1], clips[2]), seconds(1.0), fade());
    assert_eq!(next, Err(ClipOpError::TrackLocked));
    let changed = project.set_transition_kind(id, transition("wipe"));
    assert_eq!(changed, Err(ClipOpError::TrackLocked));
}
