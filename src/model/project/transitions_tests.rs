use super::*;
use crate::{
    model::{
        project::{ClipEdge, ClipSpec, TrackKind},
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

#[test]
fn an_edge_takes_one_transition_up_to_half_of_the_clip() {
    let (mut project, clips) = titles(1);
    let (entrance, exit) = (Joint::Entrance(clips[0]), Joint::Exit(clips[0]));
    let too_long = project.add_transition(entrance, seconds(2.1), fade());
    assert_eq!(too_long, Err(ClipOpError::TransitionDurationUnavailable));
    let added = project
        .add_transition(entrance, seconds(2.0), fade())
        .unwrap();
    let again = project.add_transition(entrance, seconds(1.0), fade());
    assert_eq!(again, Err(ClipOpError::TransitionPlaceTaken));
    project.add_transition(exit, seconds(2.0), fade()).unwrap();
    assert_eq!(joints(&project), [entrance, exit]);
    let longer = project.set_transition_duration(added, seconds(3.0));
    assert_eq!(longer, Err(ClipOpError::TransitionDurationUnavailable));
}

#[test]
fn a_cut_takes_the_edges_that_met_on_it() {
    let (mut project, clips) = titles(2);
    let (entrance, exit) = (Joint::Entrance(clips[1]), Joint::Exit(clips[0]));
    project.add_transition(exit, seconds(1.0), fade()).unwrap();
    project
        .add_transition(entrance, seconds(1.0), fade())
        .unwrap();
    let joined = cut(clips[0], clips[1]);
    project
        .add_transition(joined, seconds(1.0), fade())
        .unwrap();
    assert_eq!(joints(&project), [joined]);
    let refused = project.add_transition(exit, seconds(1.0), fade());
    assert_eq!(refused, Err(ClipOpError::TransitionPlaceTaken));
}

#[test]
fn edges_follow_their_clip_through_the_edits() {
    let (mut project, clips) = titles(1);
    let clip = clips[0];
    for joint in [Joint::Entrance(clip), Joint::Exit(clip)] {
        project.add_transition(joint, seconds(1.0), fade()).unwrap();
    }
    let right = project
        .split_clips(&clips, seconds(2.0), LinkPolicy::IgnoreLinks)
        .unwrap()[0];
    assert_eq!(
        joints(&project),
        [Joint::Entrance(clip), Joint::Exit(right)]
    );

    let fragment = project.copy_clip_fragment(&[clip, right]).unwrap();
    let copies = project
        .paste_clip_fragment(&fragment, seconds(10.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    let copied = [Joint::Entrance(copies[0]), Joint::Exit(copies[1])];
    assert_eq!(joints(&project)[2..], copied);
    let mut ids: Vec<_> = project.transitions().iter().map(|item| item.id()).collect();
    ids.dedup();
    assert_eq!(ids.len(), 4, "у копий свои номера");

    // Появление в секунду не помещается в клип короче двух секунд.
    project
        .trim_clip(clip, ClipEdge::End, seconds(1.5))
        .unwrap();
    assert!(!joints(&project).contains(&Joint::Entrance(clip)));
    project.delete_clip(right).unwrap();
    assert_eq!(joints(&project), copied);
}

#[test]
fn a_locked_track_is_refused() {
    let (mut project, clips) = titles(1);
    let joint = Joint::Entrance(clips[0]);
    let id = project.add_transition(joint, seconds(1.0), fade()).unwrap();
    project.tracks[0].locked = true;
    let exit = project.add_transition(Joint::Exit(clips[0]), seconds(1.0), fade());
    assert_eq!(exit, Err(ClipOpError::TrackLocked));
    let changed = project.set_transition_kind(id, transition("wipe"));
    assert_eq!(changed, Err(ClipOpError::TrackLocked));
}
