//! Эффект отдельным слоем: от плитки библиотеки до кадра и звука движка.

use super::EditorApp;
use super::creative_actions::EffectDestination;
use super::creative_tests::{chips, cut_video_app, drag, empty_app, window_on_tab};
use crate::editor::EditorAction;
use crate::library::LibraryTab;
use crate::model::project::{Clip, TrackKind};
use crate::test_support::DirectEdits;
use egui::{Event, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::timeline::VisualContent;

type Window = Harness<'static, EditorApp>;

fn layers(app: &EditorApp) -> Vec<&Clip> {
    let tracks = app.document().tracks().iter();
    tracks
        .flat_map(|track| track.clips())
        .filter(|clip| clip.is_adjustment())
        .collect()
}

/// Окно с фильмом, библиотека которого открыта на эффектах.
fn window() -> Window {
    let (mut app, _) = cut_video_app();
    app.state.clear_selection();
    window_on_tab(app, LibraryTab::Effects)
}

fn tile(window: &Window, label: &str) -> Pos2 {
    window.get_by_label(label).rect().center()
}

fn right_click(window: &mut Window, at: Pos2) {
    window.event(Event::PointerMoved(at));
    window.step();
    for pressed in [true, false] {
        window.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        window.step();
    }
    window.step();
}

#[test]
fn effect_dropped_past_the_clips_becomes_a_layer_over_them() {
    let mut window = window();
    let second = chips(&window, "talk.mp4")[1];
    let above = second.left_top() + Vec2::new(2.0, -10.0);
    let from = tile(&window, "Gaussian blur");
    drag(&mut window, from, above);

    let app = window.state();
    let [layer] = layers(app)[..] else {
        panic!("должен появиться один слой");
    };
    assert!((layer.start().as_secs_f64() - 4.0).abs() < 0.1);
    assert_eq!(
        layer.end(),
        app.document().content_duration(),
        "не длиннее монтажа"
    );
    assert_eq!(app.state.selection().clips(), [layer.id()]);
    assert!(app.document().tracks()[0].holds_only_layers());
    // Движок получил слой поверх картинки.
    let timeline = app.fake_playback().state().timeline.clone();
    let top = &timeline.visual_tracks.last().unwrap().clips[0];
    assert!(matches!(top.content, VisualContent::Adjustment));
    assert_eq!(top.effects.at(top.range.start).len(), 1);

    window.state_mut().apply_actions(vec![EditorAction::Undo]);
    assert!(
        layers(window.state()).is_empty(),
        "слой и дорожка — одна отмена"
    );
    assert_eq!(window.state().document().tracks().len(), 2);
}

#[test]
fn upper_edge_of_a_clip_takes_a_layer_and_its_middle_takes_the_effect() {
    let mut window = window();
    let first = chips(&window, "talk.mp4")[0];
    let from = tile(&window, "Vignette");
    drag(&mut window, from, first.center_top() + Vec2::new(0.0, 4.0));
    assert_eq!(layers(window.state()).len(), 1);
    // Дорожка слоя сдвинула клипы вниз.
    let first = chips(&window, "talk.mp4")[0];
    drag(&mut window, from, first.center());
    assert_eq!(layers(window.state()).len(), 1);
}

#[test]
fn sound_effect_layer_lands_above_the_sound_and_reaches_the_engine() {
    let mut window = window();
    // Звуковые эффекты стоят ниже картиночных: до них надо докрутить.
    let library = tile(&window, "Vignette");
    window.event(Event::PointerMoved(library));
    window.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: Vec2::new(0.0, -2000.0),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..40 {
        window.step();
    }
    let from = tile(&window, "Compressor");
    let sound = chips(&window, "talk.mp4")[2];
    drag(
        &mut window,
        from,
        sound.center_bottom() + Vec2::new(0.0, 60.0),
    );
    let app = window.state();
    let kinds: Vec<_> = app.document().tracks().iter().map(|it| it.kind()).collect();
    assert_eq!(
        kinds,
        [TrackKind::Video, TrackKind::Audio, TrackKind::Audio]
    );
    assert!(app.document().tracks()[1].holds_only_layers());
    let timeline = &app.fake_playback().state().timeline;
    assert_eq!(timeline.audio_layers.len(), 1);
    assert!(timeline.audio_layers[0].height > timeline.audio_clips[0].height);
}

#[test]
fn click_without_a_selection_and_the_tile_menu_both_make_a_layer() {
    let mut window = window();
    window.get_by_label("Vignette").click();
    window.step();
    window.step();
    assert_eq!(layers(window.state()).len(), 1);

    // Клип выделен: щелчок отдал бы эффект ему, а меню всё равно кладёт слой.
    let clip = window.state().document().tracks()[1].clips()[0].id();
    window.state_mut().state.select_clip(clip);
    window.step();
    let at = tile(&window, "Gaussian blur");
    right_click(&mut window, at);
    window.get_by_label("Add as layer at playhead").click();
    window.step();
    window.step();
    assert_eq!(layers(window.state()).len(), 2);
    let clip = window.state().document().clip(clip).unwrap();
    assert!(clip.effects().instances().is_empty());
}

#[test]
fn inspector_of_a_layer_shows_its_strength_and_nothing_it_lacks() {
    let mut window = window();
    window.get_by_label("Vignette").click();
    for _ in 0..4 {
        window.step();
    }
    assert!(window.query_all_by_label("Strength").count() > 0);
    for absent in ["Position & Size", "Crop", "Speed", "Opacity"] {
        assert_eq!(window.query_all_by_label(absent).count(), 0, "{absent}");
    }
}

#[test]
fn color_table_can_be_a_layer_too() {
    let (mut app, _) = cut_video_app();
    let folder = crate::test_support::TempDir::new("lut-layer");
    let file = folder.path().join("look.cube");
    std::fs::write(&file, "LUT_3D_SIZE 2\n".to_owned() + &"0 0 0\n".repeat(8)).unwrap();
    let range = crate::model::time::TimeRange::new(
        crate::model::time::Time::ZERO,
        app.document().content_duration(),
    );
    let destination = EffectDestination::Layer {
        range: range.unwrap(),
        pointed: None,
    };
    app.add_lut(destination, file);
    app.follow_shelves();
    assert_eq!(layers(&app).len(), 1);
}

#[test]
fn layer_over_an_empty_timeline_is_refused_with_a_reason() {
    let mut window = window_on_tab(empty_app(), LibraryTab::Effects);
    window.get_by_label("Vignette").click();
    window.step();
    window.step();
    assert!(layers(window.state()).is_empty());
    let notice = window.state().state.last_notice.as_deref().unwrap();
    assert!(notice.contains("Add a clip"), "{notice}");
}

/// Дорожка слоя уходит вместе с ним и возвращается отменой.
#[test]
fn deleting_layers_leaves_no_empty_tracks() {
    let mut window = window();
    let from = tile(&window, "Vignette");
    for _ in 0..3 {
        let first = chips(&window, "talk.mp4")[0];
        drag(&mut window, from, first.center_top() + Vec2::new(0.0, 4.0));
    }
    let names = |window: &Window| -> Vec<String> {
        let tracks = window.state().document().tracks().iter();
        tracks.map(|track| track.name().to_owned()).collect()
    };
    assert_eq!(names(&window), ["V4", "V3", "V2", "V1", "A1"]);

    // Средний слой: номера смыкаются.
    let middle = window.state().document().tracks()[1].clips()[0].id();
    window.state_mut().state.select_clip(middle);
    // Удаляют только то, что уже показали выбранным.
    window.step();
    window.key_press(egui::Key::Delete);
    window.step();
    window.step();
    assert_eq!(names(&window), ["V3", "V2", "V1", "A1"]);

    let rest: Vec<_> = layers(window.state()).iter().map(|it| it.id()).collect();
    window.state_mut().state.set_selection(&rest, false);
    window.step();
    window.key_press(egui::Key::Delete);
    window.step();
    window.step();
    assert_eq!(names(&window), ["V1", "A1"]);

    window.state_mut().apply_actions(vec![EditorAction::Undo]);
    assert_eq!(names(&window), ["V3", "V2", "V1", "A1"]);
    assert_eq!(layers(window.state()).len(), 2);
}

/// Последний клип унесли мышью: пока кнопка нажата, дорожка на месте, после — её нет.
#[test]
fn track_left_by_its_last_clip_disappears_when_the_button_is_released() {
    let mut window = window();
    let from = tile(&window, "Vignette");
    for _ in 0..2 {
        let first = chips(&window, "talk.mp4")[0];
        drag(&mut window, from, first.center_top() + Vec2::new(0.0, 4.0));
    }
    let count = |window: &Window| window.state().document().tracks().len();
    assert_eq!(count(&window), 4);
    // Верхний слой переезжает правее нижнего, на его дорожку.
    let boxes = chips(&window, "Vignette");
    let (upper, lower) = (boxes[0], boxes[1]);
    let start = upper.left_center() + Vec2::new(30.0, 0.0);
    let target = Pos2::new(start.x + lower.width() + 40.0, lower.center().y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.event(Event::PointerMoved(start));
    window.step();
    for event in [
        button(start, true),
        Event::PointerMoved(start.lerp(target, 0.5)),
        Event::PointerMoved(target),
    ] {
        window.event(event);
        window.step();
    }
    assert_eq!(count(&window), 4, "под рукой строки не прыгают");
    // Мышь стоит: сколько бы кадров ни прошло, слой остаётся на одной дорожке.
    let row_of_moved = |window: &Window| {
        let mut tracks = window.state().document().tracks().iter();
        tracks.position(|track| track.clips().len() == 2)
    };
    for _ in 0..5 {
        assert_eq!(row_of_moved(&window), Some(1));
        window.step();
    }
    window.event(button(target, false));
    window.step();
    window.step();
    assert_eq!(count(&window), 3);
    assert_eq!(layers(window.state()).len(), 2);
}

#[test]
fn opening_an_old_file_drops_its_empty_tracks_without_asking_to_save() {
    use crate::editor::{DocumentOrigin, SaveState};
    let (mut app, _) = cut_video_app();
    let mut document = app.document().clone();
    document.add_track(TrackKind::Audio, "A2");
    let written_at = Some(std::time::SystemTime::now());
    app.replace_document(
        document,
        DocumentOrigin::File {
            written_at,
            identity: None,
        },
    );
    assert_eq!(app.document().tracks().len(), 2);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}
