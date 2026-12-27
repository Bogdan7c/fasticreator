#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::KeyframeParameter,
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    motion::{Edge, MovePreset},
    motion_blur::ShutterAngle,
    project::{ClipSpec, MotionEdit, Speed, TrackKind, TrackState},
    time::{Time, TimeRange},
};

const OWN: ClipBlur = ClipBlur::Own(ShutterAngle::HALF_TURN);

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn five_seconds() -> TimeRange {
    TimeRange::new(Time::ZERO, seconds(5.0)).unwrap()
}

fn title() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let spec = ClipSpec::text("title", "Раз", five_seconds());
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn film() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("film", streams, seconds(30.0));
    let source = project.add_source(source).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let spec = ClipSpec::media("film", source, five_seconds(), Time::ZERO, Speed::NORMAL);
    let clip = project.add_clip(track, spec).unwrap();
    (project, clip)
}

fn moves((project, clip): &(Project, ClipId)) -> bool {
    project.clip(*clip).unwrap().moves_on_screen()
}

fn keyed(parameter: impl Into<KeyframeParameter>) -> impl Fn(&mut (Project, ClipId)) {
    let parameter = parameter.into();
    move |(project, clip)| {
        project
            .set_clip_keyframe(*clip, parameter, seconds(1.0), 40.0)
            .unwrap();
    }
}

#[test]
fn only_what_moves_across_the_frame_counts_as_motion() {
    assert!(!moves(&film()) && !moves(&title()));
    for parameter in StyleParameter::ALL {
        let mut film = film();
        keyed(parameter)(&mut film);
        let expected = !matches!(parameter, StyleParameter::Opacity | StyleParameter::Volume);
        assert_eq!(moves(&film), expected, "{parameter:?}");
    }
    for (parameter, expected) in [(TextParameter::Size, true), (TextParameter::Blur, false)] {
        let mut title = title();
        keyed(KeyframeParameter::Text(parameter))(&mut title);
        assert_eq!(moves(&title), expected, "{parameter:?}");
    }
}

#[test]
fn entrances_that_move_count_and_a_fade_does_not() {
    for (preset, expected) in [(MovePreset::Slide, true), (MovePreset::Fade, false)] {
        let mut title = title();
        let kind = MotionKind::Move {
            edge: Edge::In,
            movement: preset.movement(Subject::Letters),
        };
        title
            .0
            .edit_clip_motion(title.1, MotionEdit::Add(kind), &Knowledge::default())
            .unwrap();
        assert_eq!(moves(&title), expected, "{preset:?}");
    }
}

#[test]
fn the_choice_is_kept_by_a_split_and_a_paste_and_is_refused_on_a_locked_track() {
    let (mut project, clip) = film();
    assert_eq!(
        project.set_clips_blur(&[clip], OWN).unwrap(),
        EditOutcome::Changed
    );
    assert_eq!(
        project.set_clips_blur(&[clip], OWN).unwrap(),
        EditOutcome::Unchanged
    );
    let right = project.split_clip(clip, seconds(2.0)).unwrap();
    assert_eq!(project.clip(right).unwrap().blur(), OWN);

    project.set_clips_blur(&[right], ClipBlur::Off).unwrap();
    let copied = project.copy_clip_fragment(&[clip]).unwrap();
    project.paste_clip_attributes(&copied, &[right]).unwrap();
    assert_eq!(project.clip(right).unwrap().blur(), OWN);

    let track = project.track_of_clip(clip).unwrap().id();
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
    assert!(project.set_clips_blur(&[clip], ClipBlur::Off).is_err());
}
