use super::*;
use crate::{
    engine::plan::PlaybackPlan,
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        project::{ClipSpec, Project, TrackKind},
        text::{MovePreset, PartStyle, TextEdit, TextMotion, TextParameter},
        time::{Time, TimeRange},
    },
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Титр с секунды 1 по секунду 5.
fn titled() -> (Project, ClipId) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(seconds(1.0), seconds(5.0)).unwrap();
    let clip = project
        .add_clip(track, ClipSpec::text("title", "Раз два", range))
        .unwrap();
    (project, clip)
}

fn sent(project: &Project) -> TextContent {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let clip = &plan.montage().visual().tracks()[0].clips()[0];
    text_content("Раз два", clip)
}

#[test]
fn decoration_becomes_pixels_of_the_project() {
    let (mut project, clip) = titled();
    let edits = [
        TextEdit::Values(vec![
            (TextParameter::Size, 200.0),
            (TextParameter::OutlineWidth, 5.0),
            (TextParameter::ShadowDistance, 10.0),
            (TextParameter::ShadowAngle, 90.0),
        ]),
        TextEdit::Switch {
            layer: TextLayer::Outline,
            on: true,
        },
        TextEdit::Switch {
            layer: TextLayer::Shadow,
            on: true,
        },
        TextEdit::PartSize {
            range: 0..6,
            percent: 150.0,
        },
    ];
    for edit in edits {
        project.edit_clip_text(clip, edit).unwrap();
    }
    let content = sent(&project);
    let look = *content.look.at(MediaTime::ZERO);
    assert_eq!(look.size, 200.0);
    assert_eq!(look.outline.unwrap().width, 10.0);
    let [x, y] = look.shadow.unwrap().offset;
    assert!(x.abs() < 1e-3 && (y - 20.0).abs() < 1e-3, "{x} {y}");
    assert!(look.glow.is_none() && look.plate.is_none());
    assert_eq!(content.parts[0].size_ratio, 1.5);
    assert_eq!(content.parts[0].color, None);
    assert_eq!(PartStyle::default().size, None);
}

#[test]
fn keys_of_a_knob_reach_the_engine_at_their_moments() {
    let (mut project, clip) = titled();
    let size = KeyframeParameter::Text(TextParameter::Size);
    for (at, value) in [(0.0, 50.0), (4.0, 90.0)] {
        project
            .set_clip_keyframe(clip, size, seconds(at), value)
            .unwrap();
    }
    let content = sent(&project);
    let at = |time| {
        content
            .look
            .at(MediaTime::from_ticks(seconds(time).ticks()))
            .size
    };
    assert_eq!([at(1.0), at(3.0), at(5.0)], [50.0, 70.0, 90.0]);
}

#[test]
fn letters_move_only_while_the_title_appears() {
    let (mut project, clip) = titled();
    let motion = TextMotion {
        entrance: Some(MovePreset::Rise.movement()),
        ..TextMotion::default()
    };
    project
        .edit_clip_text(clip, TextEdit::Motion(Box::new(motion)))
        .unwrap();
    let content = sent(&project);
    let source = content.motion.as_ref().unwrap();
    let count = TextCount {
        letters: 6,
        words: 2,
        lines: 1,
    };
    let poses = |time| source.poses_at(MediaTime::from_ticks(seconds(time).ticks()), &count);
    let start = poses(1.0);
    assert_eq!(start[0].unit, TextUnit::Letter);
    assert_eq!(start[0].poses.len(), 6);
    assert_eq!(start[0].poses[0].opacity, 0.0);
    assert!(start[0].poses[0].offset[1] > 0.0);
    assert!(poses(3.0).is_empty());
}
