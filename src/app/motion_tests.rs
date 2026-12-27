//! Раздел Animate в живом окне: движение выбирают, видят на кадре, правят и отменяют.
use super::{
    creative_tests::cut_video_app,
    editing_tests::{Window, seconds},
};
use crate::test_support::DirectEdits;
use crate::{
    editor::{DocumentOrigin, EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        motion::{Edge, Motion, MotionKind, MotionPlace, Subject, TextUnit},
        project::{ClipEdge, ClipSpec, MotionEdit, Project, TrackKind},
        time::{Time, TimeRange},
    },
    ui::inspector::LivePreview,
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::timeline::{Sides, VideoEffect};

/// Окно с выделенным титром или первым клипом видео.
fn window(subject: Subject) -> (Window, ClipId) {
    let mut window = Window::new();
    let clip = if subject == Subject::Letters {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let clip = project.add_clip(track, ClipSpec::text("title", "Раз два", range));
        window.app().replace_document(project, DocumentOrigin::New);
        clip.unwrap()
    } else {
        let (app, clips) = cut_video_app();
        let document = app.document().clone();
        window.app().replace_document(document, DocumentOrigin::New);
        clips[0]
    };
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

pub(super) fn motions(window: &mut Window, clip: ClipId) -> Vec<Motion> {
    let clip = window.app().document().clip(clip).unwrap();
    clip.motions().as_slice().to_vec()
}

fn press(window: &mut Window, role: Role, label: &str) {
    window.harness.get_by_role_and_label(role, label).click();
    window.settle();
}

pub(super) fn open_menu(window: &mut Window, place: MotionPlace) {
    let plus = window.harness.get_by_label("Add animation");
    plus.scroll_to_me();
    window.settle();
    press(window, Role::Button, "Add animation");
    if place != MotionPlace::In {
        window.harness.get_by_label(place.label()).click();
        window.settle();
    }
}

pub(super) fn add(window: &mut Window, place: MotionPlace, name: &str) {
    choose(window, place, &format!("Animate: {name}"));
}

fn choose(window: &mut Window, place: MotionPlace, tile: &str) {
    open_menu(window, place);
    window.harness.get_by_label(tile).scroll_to_me();
    window.settle();
    window.harness.get_by_label(tile).click();
    window.settle();
}

/// Вид первого клипа верхней дорожки у движка.
pub(super) fn drawn(window: &mut Window, at: f64) -> media_engine::timeline::VisualStyle {
    let timeline = window.app().fake_playback().state().timeline.clone();
    let clip = &timeline.visual_tracks[0].clips[0];
    let at = media_engine::time::MediaTime::from_ticks(seconds(at).ticks());
    clip.style.visual_at(at.into())
}

#[test]
fn a_tile_adds_the_motion_opens_its_knobs_and_is_undone_at_once() {
    let (mut window, clip) = window(Subject::Picture);
    let before = window.app().document().clone();
    add(&mut window, MotionPlace::In, "Pop");
    let added = motions(&mut window, clip);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].kind().label(Subject::Picture), "Pop");
    assert_eq!(drawn(&mut window, 0.0).scale_x, 0.0);
    // Меню закрылось, ручки нового движения уже на виду, а тонкие — под «Details».
    assert!(window.harness.query_by_label("Animate: Pop").is_none());
    for shown in ["Duration", "Bounce"] {
        assert!(window.harness.query_all_by_label(shown).next().is_some());
    }
    assert!(window.harness.query_by_label("Easing").is_none());
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(window.app().document().tracks(), before.tracks());
}

/// Пока мышь на плитке, движение идёт прямо на кадре, а монтаж не меняется.
#[test]
fn a_hovered_tile_plays_on_the_frame_and_leaves_nothing_behind() {
    let (mut window, clip) = window(Subject::Picture);
    window.seek(2.0);
    let still = drawn(&mut window, 2.0);
    open_menu(&mut window, MotionPlace::In);
    let tile = window.harness.get_by_label("Animate: Zoom").rect().center();
    window.harness.hover_at(tile);
    let mut sizes = Vec::new();
    for _ in 0..8 {
        window.harness.step();
        sizes.push(drawn(&mut window, 2.0).scale_x);
    }
    let shown = &window.app().preview;
    assert!(matches!(shown, Some(LivePreview::Motion(parts)) if parts.len() == 1));
    let smallest = sizes.iter().copied().fold(f64::MAX, f64::min);
    let largest = sizes.iter().copied().fold(0.0, f64::max);
    assert!(smallest < still.scale_x && largest > smallest, "{sizes:?}");
    assert!(motions(&mut window, clip).is_empty());

    window.press(Modifiers::NONE, Key::Escape);
    window.harness.hover_at(egui::pos2(680.0, 300.0));
    window.settle();
    assert!(window.app().preview.is_none());
    assert_eq!(drawn(&mut window, 2.0), still);
}

/// Клип подрезали и растянули — появление осталось у начала, уход у конца, и длина их прежняя.
#[test]
fn trimming_on_the_timeline_keeps_both_edges() {
    let (mut window, clip) = window(Subject::Letters);
    add(&mut window, MotionPlace::In, "Fade");
    add(&mut window, MotionPlace::Out, "Fade");
    for end in [2.0, 7.0] {
        let trim = EditorCommand::TrimClip {
            clip,
            edge: ClipEdge::End,
            at: seconds(end),
        };
        window
            .app()
            .apply_actions(vec![EditorAction::Command(trim)]);
        window.settle();
        let known = window.app().document().clip(clip).unwrap().clone();
        for edge in Edge::BOTH {
            assert_eq!(known.edge_motion(edge), seconds(0.5));
        }
    }
}

#[test]
fn knobs_change_the_motion_they_belong_to() {
    let (mut window, clip) = window(Subject::Letters);
    add(&mut window, MotionPlace::In, "Rise");
    add(&mut window, MotionPlace::During, "Wave");
    let known = motions(&mut window, clip);
    assert_eq!(known[1].place(), MotionPlace::During);
    // Открыто последнее добавленное: у него и меняется деление на части.
    let shown = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some("Letters");
    let list = window.harness.get_all_by_role(Role::ComboBox).find(shown);
    list.expect("деление титра").click();
    window.settle();
    window.click("Words");
    let changed = motions(&mut window, clip);
    assert_eq!(changed[0], known[0]);
    assert!(matches!(changed[1].kind(), MotionKind::Cycle(cycle) if cycle.unit == TextUnit::Word));

    press(&mut window, Role::CheckBox, "Rise animation");
    let switched = motions(&mut window, clip);
    assert_eq!([switched[0].is_on(), switched[1].is_on()], [false, true]);
}

/// Переход из каталога приводит клип с пустого места и доходит до движка.
#[test]
fn a_transition_works_on_a_free_edge() {
    let (mut window, clip) = window(Subject::Letters);
    choose(&mut window, MotionPlace::Out, "Transition: Wipe");
    let timeline = window.app().fake_playback().state().timeline.clone();
    let shown = &timeline.visual_tracks[0].transitions;
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].sides, Sides::Exit(clip.value()));
    assert_eq!(shown[0].range.end.as_secs_f64(), 4.0);
    assert!((shown[0].range.start.as_secs_f64() - 3.0).abs() < 1e-6);
}

/// Размытие движения — тот же эффект, что в каталоге; без движения его нет вовсе.
#[test]
fn a_blur_reaches_the_picture() {
    let (mut window, _) = window(Subject::Picture);
    let radius = |window: &mut Window, at: f64| {
        let timeline = window.app().fake_playback().state().timeline.clone();
        let clip = &timeline.visual_tracks[0].clips[0];
        let at = media_engine::time::MediaTime::from_ticks(seconds(at).ticks());
        let effects = clip.effects.at(at).into_owned();
        effects.last().map(|masked| match &masked.effect {
            effect @ VideoEffect::Catalog { .. } => {
                crate::test_support::engine_knob(effect, "radius")
            }
            other => panic!("не из каталога: {other:?}"),
        })
    };
    assert_eq!(radius(&mut window, 0.0), None);
    add(&mut window, MotionPlace::In, "Blur");
    let start = radius(&mut window, 0.0).unwrap();
    let middle = radius(&mut window, 0.2).unwrap();
    assert!(start > middle && middle > 0.0, "{start} {middle}");
    assert_eq!(radius(&mut window, 2.0), Some(0.0));
}

/// Один щелчок двигает все выделенные клипы, и дальше их ручки общие.
#[test]
fn several_clips_move_alike() {
    let (mut window, first) = window(Subject::Picture);
    let video = window.app().document().tracks();
    let video = video.iter().find(|track| track.kind() == TrackKind::Video);
    let clips: Vec<_> = video.unwrap().clips().iter().map(|it| it.id()).collect();
    window.app().state.set_selection(&clips, false);
    window.settle();
    add(&mut window, MotionPlace::In, "Slide");
    let kinds: Vec<_> = clips
        .iter()
        .map(|clip| motions(&mut window, *clip)[0].kind().clone())
        .collect();
    assert!(clips.len() > 1 && kinds.iter().all(|kind| *kind == kinds[0]));
    press(&mut window, Role::CheckBox, "Slide animation");
    for clip in &clips {
        assert!(!motions(&mut window, *clip)[0].is_on());
    }
    // Одному добавили ещё: списки разошлись, и окно об этом говорит.
    let extra = EditorCommand::EditClipMotion {
        clip: first,
        edit: MotionEdit::Stretch {
            edge: Edge::Out,
            length: seconds(1.0),
        },
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(extra)]);
    window.settle();
    let note = "These clips move differently.";
    assert!(window.harness.query_by_label(note).is_some());
}

/// Общая длина из настроек достаётся новым движениям, а прежние её не замечают.
#[test]
fn the_usual_length_is_a_setting() {
    let (mut window, clip) = window(Subject::Letters);
    add(&mut window, MotionPlace::In, "Rise");
    let own = motions(&mut window, clip)[0].kind().length();
    window.app().workspace.set_motion_seconds(Some(1.25));
    window.app().follow_motion_settings();
    window.settle();
    add(&mut window, MotionPlace::Out, "Rise");
    let lengths = motions(&mut window, clip);
    let lengths: Vec<_> = lengths.iter().map(|it| it.kind().length()).collect();
    assert_eq!(lengths, [own, Some(seconds(1.25))]);
    assert_ne!(own, Some(seconds(1.25)));
}
