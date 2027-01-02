//! Анимация, физика и вставка на нескольких выделенных клипах, когда кому-то из них нельзя.
use crate::{
    app::{
        EditorApp,
        editing_tests::{Window, seconds},
        effect_placing::tests::{notice, select, selected, three_clips},
    },
    editor::{DocumentOrigin, EditorAction, EditorCommand, PhysicsEdit},
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::{ClipId, TrackId},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        motion::{Edge, MotionKind, MotionPlace},
        physics::{Physics, PhysicsRole},
        project::{ClipSpec, MotionEdit, Project, Speed, TrackKind, TrackState},
        time::{Time, TimeRange},
    },
    test_support::{DirectEdits as _, cut, transition},
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;

const LOCKED: &str = "Added to 2 clips. 1 is on a locked track.";

fn lock(project: &mut Project, track: TrackId) {
    project
        .set_track_state(track, TrackState::Lock(true))
        .unwrap();
}

/// Три клипа картинки друг над другом, средняя дорожка заперта.
fn middle_locked() -> (Window, [ClipId; 3]) {
    three_clips(|project, [_, middle, _]| lock(project, middle))
}

/// Открывает «+» у Animate и щёлкает по плитке `tile` на вкладке `place`.
fn animate(window: &mut Window, place: &str, tile: &str) {
    // Пока заперто всё выделенное, «+» под своим именем не предлагают.
    let Some(plus) = window.harness.query_by_label("Add animation") else {
        return;
    };
    plus.scroll_to_me();
    window.settle();
    window.harness.get_by_label("Add animation").click();
    window.settle();
    if place != MotionPlace::In.label() {
        window.harness.get_by_label(place).click();
        window.settle();
    }
    if let Some(found) = window.harness.query_by_label(tile) {
        found.scroll_to_me();
        window.settle();
        window.harness.get_by_label(tile).click();
        window.settle();
    }
}

fn motions(window: &Window, clip: ClipId) -> usize {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().motions().as_slice().len()
}

fn effect_count(window: &Window, clip: ClipId) -> usize {
    let document = window.harness.state().document();
    document.clip(clip).unwrap().effects().instances().len()
}

/// Кладёт размытие на `source` и берёт клип в буфер.
fn copy_with_blur(window: &mut Window, source: ClipId) {
    let blur = EditorCommand::AddClipEffect {
        clip: source,
        kind: EffectKind::from(BuiltInEffect::GaussianBlur),
        placement: EffectPlacement::Last,
    };
    window.app().apply_command(blur);
    let app: &mut EditorApp = window.app();
    app.clipboard = app.controller.document().copy_clip_fragment(&[source]).ok();
    app.state.last_notice = None;
    window.settle();
}

fn undo_restores(window: &mut Window, before: &Project) {
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(window.app().document(), before, "одна отмена на всех");
}

#[test]
fn an_animation_passes_over_a_locked_clip() {
    let (mut window, [a, b, c]) = middle_locked();
    select(&mut window, &[a, b, c]);
    let before = window.app().document().clone();
    animate(&mut window, "In", "Animate: Fade");
    assert_eq!(
        [
            motions(&window, a),
            motions(&window, b),
            motions(&window, c)
        ],
        [1, 0, 1]
    );
    assert_eq!(notice(&window), Some(LOCKED));
    assert_eq!(selected(&window), [a, b, c]);
    undo_restores(&mut window, &before);
}

#[test]
fn an_animation_of_clips_that_are_all_locked_changes_nothing() {
    let (mut window, clips) = three_clips(|project, tracks| {
        for track in tracks {
            lock(project, track);
        }
    });
    select(&mut window, &clips);
    let before = window.app().document().clone();
    animate(&mut window, "In", "Animate: Fade");
    assert_eq!(window.app().document(), &before);
    let reason = "Unlock every selected track before editing.";
    assert!(window.harness.query_by_label(reason).is_some());
}

/// Два соседних клипа с переходом на стыке и третий отдельно: у правого соседа начало занято.
fn a_taken_edge() -> (Window, [ClipId; 3]) {
    let mut window = Window::new();
    window.harness.set_size(egui::vec2(1360.0, 1100.0));
    let mut project = Project::new(Default::default());
    let upper = project.add_track(TrackKind::Video, "V2");
    let lower = project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams::only(MediaKind::Video);
    let source = MediaSourceSpec::new("talk.mp4", streams, seconds(20.0));
    let media = project
        .add_source(source.with_path("/tmp/talk.mp4"))
        .unwrap();
    let place = |project: &mut Project, track, from: f64| {
        let range = TimeRange::new(seconds(from), seconds(from + 4.0)).unwrap();
        let (video, speed) = (MediaKind::Video, Speed::NORMAL);
        // Из середины файла: переходу нужен запас по обе стороны стыка.
        let spec = ClipSpec::media_stream("talk", media, video, range, seconds(5.0), speed);
        project.add_clip(track, spec).unwrap()
    };
    let left = place(&mut project, lower, 0.0);
    let right = place(&mut project, lower, 4.0);
    let alone = place(&mut project, upper, 0.0);
    let dissolve = transition("cross_dissolve");
    project
        .add_transition(cut(left, right), seconds(1.0), dissolve)
        .unwrap();
    window.app().replace_document(project, DocumentOrigin::New);
    window.settle();
    (window, [left, right, alone])
}

/// Так отвечает ядро любому клиенту: один неподходящий клип отклоняет пакет целиком. Поэтому окно не кладёт таких в пакет.
#[test]
fn a_package_with_one_clip_that_cannot_take_it_is_refused_whole() {
    let (mut window, [_, right, alone]) = a_taken_edge();
    let join = |clip| EditorCommand::EditClipMotion {
        clip,
        edit: MotionEdit::Add(MotionKind::Join {
            edge: Edge::In,
            duration: seconds(0.5),
            effect: transition("cross_dissolve"),
        }),
    };
    let before = window.app().document().clone();
    let package = EditorCommand::Group(vec![join(alone), join(right)]);
    window.app().apply_command(package);
    assert_eq!(window.app().document(), &before, "занятый край");

    let (mut window, [a, b, _]) = middle_locked();
    let blur = |clip| EditorCommand::AddClipEffect {
        clip,
        kind: EffectKind::from(BuiltInEffect::GaussianBlur),
        placement: EffectPlacement::Last,
    };
    let before = window.app().document().clone();
    let package = EditorCommand::Group(vec![blur(a), blur(b)]);
    window.app().apply_command(package);
    assert_eq!(window.app().document(), &before, "запертая дорожка");
}

#[test]
fn a_transition_passes_over_an_edge_that_already_has_one() {
    let (mut window, [_, right, alone]) = a_taken_edge();
    select(&mut window, &[right, alone]);
    let before = window.app().document().clone();
    animate(&mut window, "In", "Transition: Wipe");
    assert_eq!([motions(&window, right), motions(&window, alone)], [0, 1]);
    assert_eq!(
        notice(&window),
        Some("Added to 1 clip. 1 already has a transition there.")
    );
    undo_restores(&mut window, &before);
}

#[test]
fn physics_passes_over_a_locked_clip() {
    let (mut window, [a, b, c]) = middle_locked();
    select(&mut window, &[a, b, c]);
    animate(&mut window, "Physics", "Physics: Cloth");
    let document = window.app().document();
    let bodies = [a, b, c].map(|clip| document.clip(clip).unwrap().physics().is_some());
    assert_eq!(bodies, [true, false, true]);
    assert_eq!(notice(&window), Some(LOCKED));
}

#[test]
fn pasted_effects_pass_over_a_locked_clip() {
    let (mut window, [a, b, c]) = middle_locked();
    copy_with_blur(&mut window, a);
    select(&mut window, &[a, b, c]);
    let before = window.app().document().clone();
    window.app().paste_effects();
    window.settle();
    assert_eq!([a, b, c].map(|clip| effect_count(&window, clip)), [1, 0, 1]);
    assert_eq!(notice(&window), Some(LOCKED));
    assert_eq!(selected(&window), [a, b, c]);
    undo_restores(&mut window, &before);
}

/// Музыка рядом с картинкой не похожа на скопированное: ей вставлять нечего.
#[test]
fn pasted_attributes_pass_over_locked_and_unlike_clips() {
    let (mut window, [a, b, c]) = three_clips(|project, [_, middle, _]| {
        let streams = MediaStreams::only(MediaKind::Audio);
        let source = MediaSourceSpec::new("music.wav", streams, seconds(8.0));
        let media = project.add_source(source).unwrap();
        let track = project.add_track(TrackKind::Audio, "A1");
        let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
        let (audio, speed) = (MediaKind::Audio, Speed::NORMAL);
        let spec = ClipSpec::media_stream("music", media, audio, range, Time::ZERO, speed);
        project.add_clip(track, spec).unwrap();
        lock(project, middle);
    });
    let music = window.clips(TrackKind::Audio)[0].id();
    copy_with_blur(&mut window, a);
    select(&mut window, &[b, c, music]);
    let before = window.app().document().clone();
    window.app().paste_attributes();
    window.settle();
    assert_eq!(
        [b, c, music].map(|clip| effect_count(&window, clip)),
        [0, 1, 0]
    );
    assert_eq!(
        notice(&window),
        Some("Added to 1 clip. 1 is on a locked track. 1 does not match the copied clip.")
    );
    undo_restores(&mut window, &before);
}

#[test]
fn pasting_nowhere_says_why_and_changes_nothing() {
    let (mut window, [a, b, c]) = three_clips(|project, [_, middle, top]| {
        lock(project, middle);
        lock(project, top);
    });
    copy_with_blur(&mut window, a);
    select(&mut window, &[b, c]);
    let before = window.app().document().clone();
    window.app().paste_effects();
    window.settle();
    assert_eq!(window.app().document(), &before);
    assert_eq!(
        notice(&window),
        Some("Nothing was added. 2 are on locked tracks.")
    );
    // Один клип — как раньше: замку отвечает само ядро своими словами.
    select(&mut window, &[b]);
    window.app().paste_effects();
    window.settle();
    assert_eq!(window.app().document(), &before);
    assert!(notice(&window).is_some_and(|text| !text.starts_with("Nothing")));
}

/// Падение обоих лежит на ключах, а кнопка в карточке одна: к физике возвращаются оба, и отмена одна.
#[test]
fn every_selected_fall_goes_back_to_physics() {
    let (mut window, [one, other, _]) = three_clips(|_, _| ());
    for clip in [one, other] {
        let falls = [
            PhysicsEdit::Add(Box::new(Physics::new(PhysicsRole::Solid))),
            PhysicsEdit::TurnIntoKeys {
                from: Time::ZERO,
                takes: Vec::new(),
            },
        ];
        let commands = falls.map(|edit| EditorCommand::EditPhysics { clip, edit });
        let actions = commands.map(EditorAction::Command);
        window.app().apply_actions(actions.into());
    }
    select(&mut window, &[one, other]);
    let on_keys = |window: &Window| {
        let document = window.harness.state().document();
        [one, other].map(|clip| {
            let physics = document.clip(clip).unwrap().physics().unwrap();
            physics.on_keys().is_some()
        })
    };
    assert_eq!(on_keys(&window), [true; 2]);
    window
        .harness
        .get_by_label("Back to physics")
        .scroll_to_me();
    window.settle();
    window.click("Back to physics");
    assert_eq!(on_keys(&window), [false; 2]);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(on_keys(&window), [true; 2], "отмена одна на обоих");
}
