//! Титр в составе монтажа: правки, разрез, перенос вида на другой клип.
use super::super::{ClipSpec, LinkPolicy, MotionEdit, TrackKind, TrackState};
use super::*;
use crate::model::{
    keyframe::KeyframeParameter,
    motion::{Edge, MotionKind, MotionPlace, MovePreset, Subject},
    text::{TextColor, TextInk, TextLayer, TextParameter},
    time::{Time, TimeRange},
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn titled(texts: &[(&str, f64)]) -> (Project, Vec<ClipId>) {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let mut start = 0.0;
    let clips = texts
        .iter()
        .map(|(text, length)| {
            let range = TimeRange::new(seconds(start), seconds(start + length)).unwrap();
            start += length;
            project
                .add_clip(track, ClipSpec::text("title", text, range))
                .unwrap()
        })
        .collect();
    (project, clips)
}

fn animate(project: &mut Project, clip: ClipId) {
    let size = KeyframeParameter::Text(TextParameter::Size);
    for (at, value) in [(0.0, 40.0), (8.0, 120.0)] {
        project
            .set_clip_keyframe(clip, size, seconds(at), value)
            .unwrap();
    }
    for (edge, preset) in [(Edge::In, MovePreset::Rise), (Edge::Out, MovePreset::Fade)] {
        let movement = preset.movement(Subject::Letters);
        let kind = MotionKind::Move { edge, movement };
        project
            .edit_clip_motion(clip, MotionEdit::Add(kind), &Knowledge::default())
            .unwrap();
    }
}

fn look(project: &Project, clip: ClipId) -> &crate::model::text::TextPresentation {
    project.clip(clip).unwrap().text_presentation().unwrap()
}

#[test]
fn a_split_title_does_not_jump_or_appear_twice() {
    let (mut project, clips) = titled(&[("Раз два", 8.0)]);
    let clip = clips[0];
    animate(&mut project, clip);
    let right = project
        .split_clips(&[clip], seconds(4.0), LinkPolicy::PreserveLinks)
        .unwrap()[0];
    let places = |clip| {
        let motions = project.clip(clip).unwrap().motions().as_slice().iter();
        motions.map(|motion| motion.place()).collect::<Vec<_>>()
    };
    assert_eq!(places(clip), [MotionPlace::In]);
    assert_eq!(places(right), [MotionPlace::Out]);
    let (left, right) = (look(&project, clip), look(&project, right));
    assert_eq!(left.style_at(seconds(4.0)).format.size, 80.0);
    assert_eq!(right.style_at(Time::ZERO).format.size, 80.0);
    assert_eq!(right.style_at(seconds(4.0)).format.size, 120.0);
}

#[test]
fn a_pasted_look_leaves_the_text_and_its_own_words_alone() {
    let (mut project, clips) = titled(&[("Раз два", 8.0), ("Другой", 2.0)]);
    let [sample, target] = clips[..] else {
        unreachable!()
    };
    animate(&mut project, sample);
    let red = TextColor::rgba(255, 0, 0, 255);
    let part = |range| TextEdit::PartColor { range, color: red };
    project
        .edit_clip_text(sample, part(0..13), &Knowledge::default())
        .unwrap();
    project
        .edit_clip_text(target, part(0..2), &Knowledge::default())
        .unwrap();
    let outline = TextEdit::Switch {
        layer: TextLayer::Outline,
        on: true,
    };
    project
        .edit_clip_text(sample, outline, &Knowledge::default())
        .unwrap();
    let clipboard = project.copy_clip_fragment(&[sample]).unwrap();
    project
        .paste_clip_attributes(&clipboard, &[target])
        .unwrap();
    let clip = project.clip(target).unwrap();
    assert!(matches!(clip.content(), ClipContent::Text { text } if text == "Другой"));
    let pasted = look(&project, target);
    assert!(pasted.style().look.is_on(TextLayer::Outline));
    assert_eq!(pasted.parts().as_slice()[0].range, 0..2);
    let motions = |clip| project.clip(clip).unwrap().motions();
    assert!(motions(target).same_as(motions(sample)));
    // Клип короче образца: лишние ключи отрезаны, картинка внутри та же.
    assert_eq!(pasted.style_at(seconds(2.0)).format.size, 60.0);
    clip.validate_animation().unwrap();
}

#[test]
fn a_locked_track_and_a_repeat_change_nothing() {
    let (mut project, clips) = titled(&[("Раз", 2.0)]);
    let edit = || TextEdit::Ink {
        ink: TextInk::Fill,
        color: TextColor::BLACK,
    };
    assert_eq!(
        project.edit_clip_text(clips[0], edit(), &Knowledge::default()),
        Ok(EditOutcome::Changed)
    );
    assert_eq!(
        project.edit_clip_text(clips[0], edit(), &Knowledge::default()),
        Ok(EditOutcome::Unchanged)
    );
    let track = project.tracks()[0].id();
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
    assert_eq!(
        project.edit_clip_text(
            clips[0],
            TextEdit::Write("Два".to_owned()),
            &Knowledge::default()
        ),
        Err(ClipOpError::TrackLocked)
    );
}

#[test]
fn deleting_the_last_key_keeps_the_size_on_screen() {
    let (mut project, clips) = titled(&[("Раз", 2.0)]);
    let size = KeyframeParameter::Text(TextParameter::Size);
    project
        .set_clip_keyframe(clips[0], size, seconds(1.0), 90.0)
        .unwrap();
    project
        .delete_clip_keyframe(clips[0], size, seconds(1.0))
        .unwrap();
    assert!(!look(&project, clips[0]).keyframes().is_animated());
    assert_eq!(look(&project, clips[0]).style().format.size, 90.0);
}
