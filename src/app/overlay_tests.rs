//! Сквозная приёмка editor-overlay поверх preview.
//!
//! Проверки не вызывают geometry helper напрямую: они рисуют настоящий `EditorApp::compose`,
//! находят нарисованные handles и посылают реальные события egui pointer/keyboard.

// Импортируем private production owner и headless frame helpers из соседнего app test-модуля.
use super::EditorApp;
use super::tests::{
    HEADLESS_WINDOW, headless_panel_sizes, pointer_events, raw_input, run_frame, run_frame_output,
    text_center, text_centers,
};
// Импортируем production config, документные действия и цвет фигур для поиска handles.
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::keyframe::StyleParameter;
use crate::model::time::Time;
use crate::state::canvas::CanvasMode;
use egui::{Context, Event, Key, Pos2, Rect, Shape, Vec2};

// Собираем приложение с одним выбранным активным видеоклипом fixture.
fn selected_preview_app() -> (EditorApp, crate::model::ids::ClipId) {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    (app, clip)
}

// Ищем реальные белые квадратные scale handles в центральной preview-area.
fn scale_handles(output: &egui::FullOutput, app: &EditorApp) -> Vec<Rect> {
    let mut handles = Vec::new();
    for clipped in &output.shapes {
        collect_scale_handles(&clipped.shape, &app.config, &mut handles);
    }
    handles.sort_by(|left, right| {
        left.center()
            .y
            .total_cmp(&right.center().y)
            .then_with(|| left.center().x.total_cmp(&right.center().x))
    });
    handles
}

// Рекурсивно отделяем canvas handles от белых фигур остальных панелей по размеру и preview bounds.
fn collect_scale_handles(shape: &Shape, config: &AppConfig, out: &mut Vec<Rect>) {
    match shape {
        Shape::Rect(rect)
            if rect.fill == config.theme.overlay_text
                && (rect.rect.width() - 12.0).abs() < 0.01
                && (rect.rect.height() - 12.0).abs() < 0.01 =>
        {
            out.push(rect.rect);
        }
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_scale_handles(nested, config, out);
            }
        }
        _ => {}
    }
}

// Ищем единственную orange rotation handle transform-mode.
fn rotation_handle(output: &egui::FullOutput, app: &EditorApp) -> Pos2 {
    let mut handles = Vec::new();
    for clipped in &output.shapes {
        collect_handle_circles(&clipped.shape, &app.config, &mut handles);
    }
    handles
        .into_iter()
        .find(|point| point.x > headless_panel_sizes(&app.config).library)
        .expect("preview draws the rotation handle for the selected active clip")
}

// Рекурсивно собираем accent circles радиуса crop/rotation handle.
fn collect_handle_circles(shape: &Shape, config: &AppConfig, out: &mut Vec<Pos2>) {
    match shape {
        Shape::Circle(circle)
            if circle.fill == config.theme.accent && (circle.radius - 6.0).abs() < 0.01 =>
        {
            out.push(circle.center);
        }
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_handle_circles(nested, config, out);
            }
        }
        _ => {}
    }
}

/// Кружок в центре выбранного объекта.
fn canvas_center(shapes: &[egui::epaint::ClippedShape]) -> Option<Pos2> {
    shapes.iter().find_map(|clipped| match &clipped.shape {
        egui::Shape::Circle(circle)
            if circle.stroke.color == egui::Color32::WHITE
                && circle.fill == egui::Color32::TRANSPARENT =>
        {
            Some(circle.center)
        }
        _ => None,
    })
}

/// Рамка выбранного клипа не закрашивает видео под собой.
#[test]
fn selection_outline_leaves_the_picture_visible() {
    let (mut app, _) = selected_preview_app();
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let center = canvas_center(&output.shapes).expect("selected clip has a centre mark");
    let covers = |shape: &egui::Shape| match shape {
        egui::Shape::Path(path) => path.closed && path.fill != egui::Color32::TRANSPARENT,
        _ => false,
    };
    assert!(
        !output.shapes.iter().any(|clipped| {
            clipped.clip_rect.contains(center)
                && clipped.shape.visual_bounding_rect().contains(center)
                && covers(&clipped.shape)
        }),
        "the overlay must not be filled"
    );
}

// Move проходит полный маршрут и Undo возвращает один законченный gesture.
#[test]
fn canvas_move_reaches_controller_and_one_undo_restores_it() {
    let (mut app, clip) = selected_preview_app();
    let before = app
        .document()
        .clip(clip)
        .expect("fixture clip exists")
        .style()
        .clone();
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let center = canvas_center(&output.shapes)
        .expect("selected active clip draws a synthetic transform probe");
    let moved = center + Vec2::new(42.0, 19.0);
    let _ = run_frame(&context, &mut app, pointer_events(center, true), 0.05);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(moved)], 0.10);
    assert_ne!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style()
            .pos_x,
        before.pos_x,
        "drag preview reaches the document before release"
    );
    let _ = run_frame(&context, &mut app, pointer_events(moved, false), 0.15);
    assert!(
        app.controller.can_undo(),
        "one completed drag creates history"
    );
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style(),
        &before
    );
    assert!(
        !app.controller.can_undo(),
        "the whole move was one history entry"
    );
}

// Canvas не затирает базовую позицию, когда этот параметр уже принадлежит keyframe-дорожке.
#[test]
fn canvas_move_updates_an_existing_position_keyframe_at_the_playhead() {
    let (mut app, clip) = selected_preview_app();
    let mut base = app.document().clip(clip).unwrap().style().clone();
    base.pos_x = 17.0;
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SetClipStyle {
        clip,
        style: base,
    })]);
    app.apply_actions(vec![EditorAction::Command(
        EditorCommand::SetClipKeyframe {
            clip,
            parameter: StyleParameter::PositionX.into(),
            at: Time::ZERO,
            value: 0.0,
        },
    )]);
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let center = canvas_center(&output.shapes).expect("keyed transform probe is visible on canvas");
    let moved = center + Vec2::new(42.0, 0.0);

    let _ = run_frame(&context, &mut app, pointer_events(center, true), 0.05);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(moved)], 0.10);
    let during_drag = app.document().clip(clip).unwrap();
    assert_ne!(
        during_drag
            .keyframes()
            .track(StyleParameter::PositionX)
            .unwrap()
            .key_at(Time::ZERO)
            .unwrap()
            .value,
        0.0,
        "canvas drag writes the existing position track at the playhead"
    );
    assert_eq!(
        during_drag.style().pos_x,
        17.0,
        "keyed canvas drag must not overwrite the hidden constant base"
    );
    let _ = run_frame(&context, &mut app, pointer_events(moved, false), 0.15);
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(
        app.document()
            .clip(clip)
            .unwrap()
            .keyframes()
            .track(StyleParameter::PositionX)
            .unwrap()
            .key_at(Time::ZERO)
            .unwrap()
            .value,
        0.0,
        "one undo restores the key value from before this gesture"
    );
}

// Scale и rotation используют нарисованные handles, а не программную установку style.
#[test]
fn canvas_scale_and_rotate_change_the_same_style_seen_by_inspector() {
    let (mut app, clip) = selected_preview_app();
    let before = app
        .document()
        .clip(clip)
        .expect("fixture clip exists")
        .style()
        .clone();
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let handles = scale_handles(&output, &app);
    assert_eq!(handles.len(), 4, "overlay paints four scale handles");
    let bottom_right = handles[3].center();
    let scaled = bottom_right - Vec2::new(34.0, 22.0);
    let _ = run_frame(&context, &mut app, pointer_events(bottom_right, true), 0.05);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(scaled)], 0.10);
    let _ = run_frame(&context, &mut app, pointer_events(scaled, false), 0.15);
    let after_scale = app
        .document()
        .clip(clip)
        .expect("clip remains present")
        .style()
        .clone();
    assert_ne!(after_scale.scale_x(), before.scale_x());
    assert_eq!(
        after_scale.scale_x(),
        after_scale.scale_y(),
        "uniform mode stays proportional"
    );
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.20));
    let rotate = rotation_handle(&output, &app);
    let rotated = rotate + Vec2::new(28.0, 12.0);
    let _ = run_frame(&context, &mut app, pointer_events(rotate, true), 0.25);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(rotated)], 0.30);
    let _ = run_frame(&context, &mut app, pointer_events(rotated, false), 0.35);
    assert_ne!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style()
            .rotation,
        after_scale.rotation,
        "rotation handle writes the same document style inspector reads"
    );
}

// Crop имеет собственную transaction: Apply даёт history, а Undo возвращает crop и исходный style.
#[test]
fn canvas_crop_apply_is_separate_from_timeline_and_undo_restores_it() {
    let (mut app, clip) = selected_preview_app();
    let before = app
        .document()
        .clip(clip)
        .expect("fixture clip exists")
        .style()
        .clone();
    let timeline = app
        .document()
        .clip(clip)
        .expect("fixture clip exists")
        .timeline();
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let crop_button = text_centers(&output.shapes, "Crop")
        .into_iter()
        .find(|point| point.x < HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector)
        .expect("video overlay exposes Crop mode");
    let _ = run_frame(&context, &mut app, pointer_events(crop_button, true), 0.05);
    let _ = run_frame(&context, &mut app, pointer_events(crop_button, false), 0.10);
    assert_eq!(
        app.state.canvas.mode(),
        CanvasMode::Crop,
        "Crop click switches the real canvas mode"
    );
    assert!(
        app.controller.gesture_active(),
        "crop mode opens one explicit transaction"
    );
    let crop_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.15));
    let mut crop_handles = Vec::new();
    for clipped in &crop_frame.shapes {
        collect_handle_circles(&clipped.shape, &app.config, &mut crop_handles);
    }
    crop_handles.sort_by(|left, right| {
        left.y
            .total_cmp(&right.y)
            .then_with(|| left.x.total_cmp(&right.x))
    });
    let top_left = *crop_handles
        .first()
        .expect("crop mode paints its own handles");
    let cropped = top_left + Vec2::new(36.0, 24.0);
    let _ = run_frame(&context, &mut app, pointer_events(top_left, true), 0.20);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(cropped)], 0.25);
    let _ = run_frame(&context, &mut app, pointer_events(cropped, false), 0.30);
    let during_crop = app.document().clip(clip).expect("clip remains present");
    assert!(during_crop.style().crop().left() > 0.0 || during_crop.style().crop().top() > 0.0);
    assert_eq!(
        during_crop.timeline(),
        timeline,
        "crop never changes the timeline range"
    );
    let apply_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.35));
    let apply = text_center(&apply_frame.shapes, "Apply").expect("crop mode exposes Apply");
    let _ = run_frame(&context, &mut app, pointer_events(apply, true), 0.40);
    let _ = run_frame(&context, &mut app, pointer_events(apply, false), 0.45);
    assert!(!app.controller.gesture_active());
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style(),
        &before
    );
}

// Escape отменяет live move даже когда pointer уже покинул исходную рамку.
#[test]
fn canvas_escape_restores_the_start_style_without_history() {
    let (mut app, clip) = selected_preview_app();
    let before = app
        .document()
        .clip(clip)
        .expect("fixture clip exists")
        .style()
        .clone();
    let context = Context::default();
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let center = canvas_center(&output.shapes).expect("overlay is visible");
    let moved = center + Vec2::new(55.0, -16.0);
    let _ = run_frame(&context, &mut app, pointer_events(center, true), 0.05);
    let _ = run_frame(&context, &mut app, vec![Event::PointerMoved(moved)], 0.10);
    assert_ne!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style(),
        &before
    );
    let _ = run_frame(
        &context,
        &mut app,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        0.15,
    );
    assert_eq!(
        app.document()
            .clip(clip)
            .expect("clip remains present")
            .style(),
        &before
    );
    assert!(
        !app.controller.can_undo(),
        "cancelled canvas gesture leaves no history entry"
    );
}
