//! Сквозные проверки contextual inspector через настоящий headless egui-кадр.

use egui::{
    Color32, Context, Event, Key, Modifiers, MouseWheelUnit, Pos2, Shape, TouchPhase, Vec2,
};
use egui_kittest::{Harness, kittest::Queryable as _};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::project::Speed;
use crate::model::project::{ClipContent, TrackState};

use super::EditorApp;
use super::tests::{
    HEADLESS_WINDOW, headless_panel_sizes, key_press, number_field_centers, open_number_field,
    raw_input, run_frame, run_frame_output, run_headless_click, text_center, text_centers,
    text_input,
};

/// Находим настоящие белые scale handles canvas, а не рисуем модельную геометрию в тесте заново.
fn canvas_scale_handle_span(output: &egui::FullOutput) -> f32 {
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

// Ромб inspector проходит настоящий UI-маршрут: add и delete меняют только дорожки selected clip.
#[test]
fn keyframe_diamond_adds_and_removes_a_track_on_the_selected_clip() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();
    let inspector_pointer = Pos2::new(HEADLESS_WINDOW.x - 150.0, 200.0);

    // Keyframes стоят после остальных свойств; прокручиваем настоящую область inspector-а.
    let _ = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    for step in 0..6 {
        let wheel = vec![
            Event::PointerMoved(inspector_pointer),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, -180.0),
                phase: TouchPhase::Move,
                modifiers: Modifiers::default(),
            },
        ];
        let _ = run_frame(&context, &mut app, wheel, 0.1 + f64::from(step) * 0.1);
    }
    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.8));
    let diamond = text_centers(&frame.shapes, "◇")
        .into_iter()
        .find(|point| point.x > HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector)
        .expect("selected clip exposes an unanimated keyframe diamond");

    run_headless_click(&context, &mut app, diamond);
    assert!(
        app.document().clip(clip).unwrap().keyframes().is_animated(),
        "diamond click must reach the controller and add one keyframe"
    );

    // После появления Hold/Linear строка может слегка изменить свою геометрию; берём новый
    // центр реально нарисованного заполненного ромба, а не предполагаем старые координаты.
    let after_add = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.9));
    let active_diamond = text_centers(&after_add.shapes, "◆")
        .into_iter()
        .find(|point| point.x > HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector)
        .expect("added keyframe draws a filled diamond");
    run_headless_click(&context, &mut app, active_diamond);
    assert!(
        !app.document().clip(clip).unwrap().keyframes().is_animated(),
        "second click at the same playhead removes that exact keyframe"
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
    // У кнопки нет надписи: пользователь видит стрелку, а имя достаётся подсказке.
    let mut window = Harness::builder()
        .with_size(HEADLESS_WINDOW)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    window.step();
    window.get_by_label("Reset Position & Size").click();
    window.step();

    let app = window.state();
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
    // Кликаем туда, где инспектор рисует текущий текст поля: это точно внутри поля при любой
    // ширине панели, а смещение от края окна устаревает вместе с геометрией.
    let inspector_left = HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector;
    let field = text_centers(&frame.shapes, "Title")
        .into_iter()
        .find(|point| point.x > inspector_left && (point.y - text_label.y).abs() < 4.0)
        .expect("inspector draws the current text inside the text field");
    run_headless_click(&context, &mut app, field);
    // Клик ставит курсор в слово: как пользователь, переносим его в конец перед дописыванием.
    let _ = run_frame(&context, &mut app, key_press(Key::End), 0.15);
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
