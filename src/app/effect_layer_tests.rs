//! Эффект отдельным слоем: от плитки библиотеки до кадра и звука движка.

use super::EditorApp;
use super::creative_actions::EffectDestination;
use super::creative_tests::{chips, cut_video_app, drag, empty_app, window_on_tab};
use crate::editor::EditorAction;
use crate::library::LibraryTab;
use crate::model::project::{Clip, TrackKind};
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
    assert_eq!(top.effects.len(), 1);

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
