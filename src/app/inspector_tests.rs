//! Сквозные проверки contextual inspector через настоящий headless egui-кадр.

use eframe::egui::{Color32, Context, Key, Pos2, Shape};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::project::Speed;
use crate::model::project::{ClipContent, TrackState};

use super::EditorApp;
use super::tests::{
    HEADLESS_WINDOW, key_press, number_field_centers, open_number_field, raw_input, run_frame,
    run_frame_output, run_headless_click, text_center, text_input,
};

/// Находим настоящие белые scale handles canvas, а не рисуем модельную геометрию в тесте заново.
fn canvas_scale_handle_span(output: &eframe::egui::FullOutput) -> f32 {
    let mut centers = Vec::new();
    for clipped in &output.shapes {
        collect_canvas_scale_handle_centers(&clipped.shape, &mut centers);
    }
    let min_x = centers
        .iter()
        .map(|center| center.x)
        .reduce(f32::min)
        .expect("selected visual clip draws scale handles");
    let max_x = centers
        .iter()
        .map(|center| center.x)
        .reduce(f32::max)
        .expect("selected visual clip draws scale handles");
    max_x - min_x
}

/// Рекурсивно отделяем 12-point white canvas handles от обычных фигур egui.
fn collect_canvas_scale_handle_centers(shape: &Shape, centers: &mut Vec<Pos2>) {
    match shape {
        Shape::Rect(rect)
            if rect.fill == Color32::WHITE
                && (rect.rect.width() - 12.0).abs() < f32::EPSILON
                && (rect.rect.height() - 12.0).abs() < f32::EPSILON =>
        {
            centers.push(rect.rect.center());
        }
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_canvas_scale_handle_centers(nested, centers);
            }
        }
        _ => {}
    }
}

/// Настоящий ввод в mixed field создаёт атомарный group и одна отмена возвращает оба клипа.
#[test]
fn mixed_scale_edit_reaches_both_clips_and_undo_restores_them_together() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::ClipsWithGaps),
    );
    let first = app.document().tracks()[1].clips()[0].id();
    let second = app.document().tracks()[1].clips()[1].id();
    app.state.set_selection(&[first, second], false);
    let context = Context::default();

    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let scale = number_field_centers(&frame.shapes, &app.config)[0];
    open_number_field(&context, &mut app, scale, 0.1);
    let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);

    for clip in [first, second] {
        assert_eq!(app.document().clip(clip).unwrap().style().scale_x(), 80.0);
    }
    assert!(
        app.controller.can_undo(),
        "multi-edit должен быть undo-able"
    );

    app.apply_actions(vec![EditorAction::Undo]);
    for clip in [first, second] {
        assert_eq!(app.document().clip(clip).unwrap().style().scale_x(), 100.0);
    }
    assert!(
        !app.controller.can_undo(),
        "одна отмена должна вернуть всю atomic group"
    );
}

/// Правка scale в inspector меняет уже нарисованную геометрию тестового canvas.
#[test]
fn inspector_transform_edit_changes_the_visible_canvas_geometry() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();

    let before = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let before_span = canvas_scale_handle_span(&before);
    let scale = number_field_centers(&before.shapes, &app.config)[0];
    open_number_field(&context, &mut app, scale, 0.1);
    let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);
    let after = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.4));

    assert_eq!(app.document().clip(clip).unwrap().style().scale_x(), 80.0);
    assert!(
        canvas_scale_handle_span(&after) < before_span,
        "canvas должен рисовать меньшую рамку из того же ClipStyle, который изменил inspector"
    );
}

/// Смена selection во время number draft не даёт старому Enter изменить новый объект.
#[test]
fn selection_change_discards_the_old_number_draft_before_enter() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::ClipsWithGaps),
    );
    let first = app.document().tracks()[1].clips()[0].id();
    let second = app.document().tracks()[1].clips()[1].id();
    app.state.select_clip(first);
    let context = Context::default();

    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let position_x = number_field_centers(&first_frame.shapes, &app.config)[1];
    open_number_field(&context, &mut app, position_x, 0.1);
    let _ = run_frame(&context, &mut app, text_input("250"), 0.2);

    // Selection меняется до Enter: новый inspector scope обязан получить другие widget IDs.
    app.state.select_clip(second);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.25);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);

    assert_eq!(app.document().clip(first).unwrap().style().pos_x, 0.0);
    assert_eq!(app.document().clip(second).unwrap().style().pos_x, 0.0);
    assert!(
        !app.controller.can_undo(),
        "неподтверждённый старый draft не должен попасть в историю"
    );
}

/// Замок блокирует и контрол UI, и всё равно остаётся проверяемым барьером модели.
#[test]
fn locked_track_blocks_the_inspector_before_a_style_command_is_created() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let track = app.document().tracks()[2].id();
    let clip = app.document().tracks()[2].clips()[0].id();
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SetTrackState {
        track,
        state: TrackState::Lock(true),
    })]);
    app.state.select_clip(clip);
    let context = Context::default();

    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let scale = number_field_centers(&frame.shapes, &app.config)[0];
    open_number_field(&context, &mut app, scale, 0.1);
    let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);

    assert_eq!(app.document().clip(clip).unwrap().style().scale_x(), 100.0);
    assert!(matches!(
        app.document().clip(clip).unwrap().content(),
        ClipContent::Media(_)
    ));
}

/// Локальный Reset Position & Size не захватывает несоседние audio/speed свойства клипа.
#[test]
fn reset_position_and_size_preserves_speed_and_clip_volume() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    let mut style = app.document().clip(clip).unwrap().style().clone();
    style.set_scale_axes(145.0, 145.0);
    style.pos_x = 240.0;
    style.pos_y = -120.0;
    style.rotation = 30.0;
    style.volume = 37.0;
    app.apply_actions(vec![
        EditorAction::Command(EditorCommand::SetClipStyle { clip, style }),
        EditorAction::Command(EditorCommand::SetClipSpeed {
            clip,
            speed: Speed::from_multiplier(2.0).unwrap(),
        }),
    ]);
    app.state.select_clip(clip);
    let context = Context::default();

    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let reset = text_center(&frame.shapes, "Reset Position & Size")
        .expect("transform section must expose its local reset");
    run_headless_click(&context, &mut app, reset);

    let clip = app.document().clip(clip).unwrap();
    assert_eq!(clip.style().scale_x(), 100.0);
    assert_eq!(clip.style().scale_y(), 100.0);
    assert_eq!(clip.style().pos_x, 0.0);
    assert_eq!(clip.style().pos_y, 0.0);
    assert_eq!(clip.style().rotation, 0.0);
    assert_eq!(clip.style().volume, 37.0);
    assert_eq!(clip.speed().multiplier(), 2.0);
}

/// Текстовая секция меняет document content через panel → action → controller и одна Undo его возвращает.
#[test]
fn text_field_change_is_saved_in_the_document_and_undo_restores_it() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::MixedMedia),
    );
    let clip = app.document().tracks()[0].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();

    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let text_label =
        text_center(&frame.shapes, "Text content").expect("text clip must expose the text section");
    let field = Pos2::new(HEADLESS_WINDOW.x - 92.0, text_label.y);
    run_headless_click(&context, &mut app, field);
    let _ = run_frame(&context, &mut app, text_input(" revised"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);

    assert_eq!(
        app.document().clip(clip).unwrap().content(),
        &ClipContent::Text {
            text: "Title revised".to_owned()
        }
    );
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(
        app.document().clip(clip).unwrap().content(),
        &ClipContent::Text {
            text: "Title".to_owned()
        }
    );
}
