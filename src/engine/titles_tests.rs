use super::*;
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    engine::plan::PlaybackPlan,
    model::{
        ids::ClipId,
        keyframe::KeyframeParameter,
        motion::{Edge, MotionKind, MovePreset, Subject},
        project::{ClipEdge, ClipSpec, MotionEdit, Project, TrackKind},
        settings::FrameSize,
        text::{PartStyle, TextEdit, TextParameter, WordTime, WordTimes},
        time::{Time, TimeRange},
    },
};
use media_engine::timeline::Digits;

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
        project
            .edit_clip_text(clip, edit, &Knowledge::default())
            .unwrap();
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
    let kind = MotionKind::Move {
        edge: Edge::In,
        movement: MovePreset::Rise.movement(Subject::Letters),
    };
    project
        .edit_clip_motion(clip, MotionEdit::Add(kind))
        .unwrap();
    let content = sent(&project);
    let source = content.motion.as_ref().unwrap();
    let count = TextCount {
        scale: 1.0,
        letters: 6,
        words: 2,
        lines: 1,
    };
    let poses = |time| source.poses_at(MediaTime::from_ticks(seconds(time).ticks()).into(), &count);
    let start = poses(1.0);
    assert_eq!(start[0].unit, TextUnit::Letter);
    assert_eq!(start[0].poses.len(), 6);
    assert_eq!(start[0].poses[0].opacity, 0.0);
    assert!(start[0].poses[0].offset[1] > 0.0);
    assert!(poses(3.0).is_empty());
    // Буквы ужались вдвое — вдвое короче и их путь.
    let squeezed = TextCount {
        scale: 0.5,
        ..count
    };
    let at = MediaTime::from_ticks(seconds(1.0).ticks());
    let half = source.poses_at(at.into(), &squeezed);
    assert_eq!(
        half[0].poses[0].offset[1],
        start[0].poses[0].offset[1] / 2.0
    );
}

/// Когда звучат слова титра, который занимает секунды с 1 по 5.
fn word_seconds(project: &Project, place: usize) -> Vec<f64> {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let clip = &plan.montage().visual().tracks()[0].clips()[place];
    let content = text_content("Раз два", clip);
    let starts = content.word_starts.iter();
    starts.map(|start| start.as_secs_f64()).collect()
}

#[test]
fn words_stay_on_their_sound_when_the_title_is_cut_and_trimmed() {
    let (mut project, clip) = titled();
    assert!(
        word_seconds(&project, 0).is_empty(),
        "выделения никто не просил"
    );
    let switch = TextEdit::Switch {
        layer: TextLayer::Spoken,
        on: true,
    };
    project
        .edit_clip_text(clip, switch, &Knowledge::default())
        .unwrap();
    // Слов одинаковой длины два, а клип длится четыре секунды.
    assert_eq!(word_seconds(&project, 0), [1.0, 3.0]);

    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(seconds(1.0), seconds(5.0)).unwrap();
    let word = |text, start| WordTime {
        text,
        start: seconds(start),
        end: seconds(start + 0.5),
    };
    let words = WordTimes::restore(vec![word(0..6, 0.5), word(7..13, 2.5)], "Раз два").unwrap();
    let spec = ClipSpec::caption("Раз два", range, words);
    let clip = project.add_clip(track, spec).unwrap();
    let switch = TextEdit::Switch {
        layer: TextLayer::Spoken,
        on: true,
    };
    project
        .edit_clip_text(clip, switch, &Knowledge::default())
        .unwrap();
    assert_eq!(word_seconds(&project, 0), [1.5, 3.5]);
    project
        .trim_clip(clip, ClipEdge::Start, seconds(2.0))
        .unwrap();
    assert_eq!(word_seconds(&project, 0), [1.5, 3.5], "обрезан слева");
    project
        .trim_clip(clip, ClipEdge::Start, seconds(0.5))
        .unwrap();
    assert_eq!(word_seconds(&project, 0), [1.5, 3.5], "растянут влево");
    project.split_clip(clip, seconds(3.0)).unwrap();
    assert_eq!(word_seconds(&project, 0), [1.5, 3.5], "левая половина");
    assert_eq!(word_seconds(&project, 1), [1.5, 3.5], "правая половина");
    project.move_clip(clip, track, seconds(0.0)).unwrap();
    assert_eq!(
        word_seconds(&project, 0),
        [1.0, 3.0],
        "сдвинут вместе со словами"
    );
}

/// Нетронутый титр стоит посреди кадра, а субтитр — внизу: по этим числам буквы кладут на лица и поверхности.
#[test]
fn letters_are_measured_from_the_middle_of_the_frame() {
    let frame = FrameSize::new(1920, 1080).unwrap();
    let range = TimeRange::new(Time::ZERO, seconds(3.0)).unwrap();
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let title = ClipSpec::text("title", "HHHH", range);
    let title = project.add_clip(track, title).unwrap();
    let area = letters_area(project.clip(title).unwrap(), Time::ZERO, frame).unwrap();
    assert!(
        area.center.x.abs() < 10.0 && area.center.y.abs() < 40.0,
        "{area:?}"
    );
    assert!((50.0..1920.0).contains(&area.size.x), "{area:?}");
    let track = project.add_track(TrackKind::Text, "T2");
    let words = ClipSpec::subtitle("words", "HHHH", range);
    let words = project.add_clip(track, words).unwrap();
    let area = letters_area(project.clip(words).unwrap(), Time::ZERO, frame).unwrap();
    assert!(area.center.x.abs() < 10.0, "{area:?}");
    assert!((250.0..540.0).contains(&area.center.y), "{area:?}");
}

/// Число бежит к написанному, а место титра всё это время меряют по итогу: плашка вокруг не дрожит.
#[test]
fn a_counting_number_changes_the_text_but_not_its_place() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Text, "T1");
    let range = TimeRange::new(seconds(1.0), seconds(5.0)).unwrap();
    let spec = ClipSpec::text("title", "$12 500", range);
    let title = project.add_clip(track, spec).unwrap();
    project
        .edit_clip_text(title, TextEdit::Count(Some(0.0)), &Knowledge::default())
        .unwrap();
    let counted = KeyframeParameter::Text(TextParameter::Counted);
    for (at, value) in [(0.0, 0.0_f32), (2.0, 100.0)] {
        project
            .set_clip_keyframe(title, counted, seconds(at), value)
            .unwrap();
    }
    let plan = PlaybackPlan::snapshot(&project).unwrap();
    let clip = &plan.montage().visual().tracks()[0].clips()[0];
    let content = text_content("$12 500", clip);
    let shown = |at: f64| {
        let at = to_media_time(seconds(at));
        content.shown_at(at.into()).text.clone()
    };
    assert_eq!(
        (shown(1.0), shown(3.0)),
        ("$0".to_owned(), "$12 500".to_owned())
    );
    let middle = shown(2.0);
    assert!(middle != "$0" && middle != "$12 500", "{middle}");
    assert_eq!(content.digits, Digits::Even);

    let frame = project.settings().frame_size();
    let clip = project.clip(title).unwrap();
    assert_eq!(
        letters_area(clip, seconds(1.0), frame),
        letters_area(clip, seconds(4.0), frame)
    );
}
