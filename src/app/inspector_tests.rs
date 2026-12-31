//! Сквозные проверки contextual inspector через настоящий headless egui-кадр.

use crate::test_support::DirectEdits;
use egui::{Color32, Context, Event, Key, Modifiers, Pos2, Shape, Vec2};
use egui_kittest::{Harness, kittest::Queryable as _};

use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::fixtures::{Fixture, FixtureId};
use crate::model::keyframe::StyleParameter;
use crate::model::project::GapPolicy;
use crate::model::project::Speed;
use crate::model::project::{ClipContent, TrackState};
use crate::state::key_desk::KeyframeSelection;
use crate::test_support::fixture_project;

use crate::model::time::Time;
use crate::state::player::TransportAction;

use super::EditorApp;
use super::tests::{
    HEADLESS_WINDOW, diamond_centers, headless_panel_sizes, key_press, number_field_centers,
    open_number_field, raw_input, run_frame, run_frame_output, run_headless_click, text_input,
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
    let _ = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.8));
    let diamond = diamond_centers(&frame.shapes, /* solid */ false)
        .into_iter()
        .find(|point| point.x > HEADLESS_WINDOW.x - headless_panel_sizes(&app.config).inspector)
        .expect("selected clip exposes an unanimated keyframe diamond");

    run_headless_click(&context, &mut app, diamond);
    assert!(
        app.document().clip(clip).unwrap().keyframes().is_animated(),
        "diamond click must reach the controller and add one keyframe"
    );

    let after_add = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.9));
    let active_diamond = diamond_centers(&after_add.shapes, /* solid */ true)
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
        EditorAction::Command(EditorCommand::SetClipSpeeds {
            paces: vec![crate::model::project::ClipPace {
                clip,
                speed: Speed::from_multiplier(2.0).unwrap().into(),
            }],
            gap: crate::model::project::GapPolicy::Keep,
            links: crate::model::project::LinkPolicy::PreserveLinks,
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
    assert_eq!(clip.speed().first().multiplier(), 2.0);
}

/// Титр меняется с каждой буквой, а отменяется набор целиком. `Escape` возвращает прежний текст.
#[test]
fn typing_a_title_is_live_and_one_undo_step() {
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::MixedMedia),
    );
    let clip = app.document().tracks()[0].clips()[0].id();
    app.state.select_clip(clip);
    let mut window = Harness::builder()
        .with_size(HEADLESS_WINDOW)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    let text = |window: &Harness<'_, EditorApp>| match window
        .state()
        .document()
        .clip(clip)
        .unwrap()
        .content()
    {
        ClipContent::Text { text } => text.clone(),
        _ => panic!("в клипе титр"),
    };
    let start_typing = |window: &mut Harness<'_, EditorApp>| {
        window
            .get_by_role(egui::accesskit::Role::MultilineTextInput)
            .focus();
        window.step();
        window.key_press_modifiers(Modifiers::CTRL, Key::End);
        window.step();
    };
    let type_text = |window: &mut Harness<'_, EditorApp>, part: &str| {
        window.event(egui::Event::Text(part.to_owned()));
        window.step();
        window.step();
    };
    window.step();

    start_typing(&mut window);
    type_text(&mut window, " one");
    assert_eq!(text(&window), "Title one", "картинка ждёт конца набора");
    type_text(&mut window, " two");
    window.key_press(Key::Enter);
    window.step();
    type_text(&mut window, "three");
    assert_eq!(text(&window), "Title one two\nthree");

    window.key_press(Key::Escape);
    window.step();
    window.step();
    assert_eq!(text(&window), "Title");

    start_typing(&mut window);
    type_text(&mut window, " A");
    type_text(&mut window, "B");
    let app = window.state_mut();
    app.apply_actions(vec![EditorAction::FinishTyping, EditorAction::Undo]);
    assert_eq!(text(&window), "Title");
}

/// У свойства с ключами постоянное значение ничего не решает: поле показывает анимацию,
/// правка ставит ключ на курсоре, а сброс снимает и ключи.
#[test]
fn editing_an_animated_property_sets_a_key_at_the_playhead() {
    let mut project = Fixture::load(FixtureId::Demo).into_project();
    let clip = project.tracks()[2].clips()[0].id();
    let start = project.clip(clip).unwrap().start();
    project
        .set_clip_keyframe(clip, StyleParameter::Opacity.into(), Time::ZERO, 20.0)
        .unwrap();
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    app.state.select_clip(clip);
    let later = Time::from_ticks(start.ticks() + 35_280_000);
    app.apply_transport_action(TransportAction::Seek(later));
    let mut window = Harness::builder()
        .with_size(egui::vec2(1360.0, 1200.0))
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    window.step();
    let slider = window
        .get_all_by_label("Opacity")
        .map(|node| node.rect())
        .find(|rect| rect.width() > 60.0 && rect.height() < 30.0)
        .expect("ползунок прозрачности на экране");
    let middle = slider.center();
    window.event(Event::PointerMoved(middle));
    window.step();
    window.event(pointer_button(middle, true));
    window.step();
    window.event(Event::PointerMoved(middle + Vec2::new(8.0, 0.0)));
    window.step();
    window.event(pointer_button(middle + Vec2::new(8.0, 0.0), false));
    window.step();
    window.step();

    let shown = |window: &Harness<'_, EditorApp>, at| {
        let clip = window.state().document().clip(clip).unwrap();
        clip.evaluated_style_at(at).opacity
    };
    assert!(shown(&window, later) > 20.0, "правка не дошла до картинки");
    assert_eq!(shown(&window, start), 20.0);

    window.get_by_label("Reset Opacity & Blend mode").click();
    window.step();
    window.step();
    assert_eq!(shown(&window, start), 100.0);
    assert_eq!(shown(&window, later), 100.0);
}

fn pointer_button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::default(),
    }
}

/// Панель округляет числа на экране, но сама документ не меняет: ни ключей между ключами,
/// ни «несохранённых изменений» от одного просмотра.
#[test]
fn looking_at_a_fractional_value_changes_nothing() {
    let mut project = fixture_project(FixtureId::Demo);
    let (clip, start) = {
        let clip = &project.tracks()[2].clips()[0];
        (clip.id(), clip.start())
    };
    for (at, value) in [(0, 100.0), (3 * 35_280_000, 50.0)] {
        project
            .set_clip_keyframe(
                clip,
                StyleParameter::Scale.into(),
                Time::from_ticks(at),
                value,
            )
            .unwrap();
    }
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    app.state.select_clip(clip);
    let before = app.document().clone();
    let mut window = Harness::builder()
        .with_size(HEADLESS_WINDOW)
        .build_ui_state(|ui, app: &mut EditorApp| app.compose(ui), app);
    for frame in 1..8 {
        let at = Time::from_ticks(start.ticks() + frame * 35_280_000 / 30);
        window
            .state_mut()
            .apply_transport_action(TransportAction::Seek(at));
        window.step();
        window.step();
    }
    assert_eq!(window.state().document(), &before);
}

/// Delete по выделенному ключу убирает ключ, а клип остаётся и после второго нажатия: его последним не выбирали.
#[test]
fn delete_removes_the_selected_keyframe_and_spares_the_clip() {
    let mut project = fixture_project(FixtureId::Demo);
    let clip = project.tracks()[2].clips()[0].id();
    let parameter = StyleParameter::Scale.into();
    project
        .set_clip_keyframe(clip, parameter, Time::ZERO, 80.0)
        .unwrap();
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    app.state.select_clip(clip);
    app.state.toggle_key_panel();
    app.state.choose_keys(vec![KeyframeSelection {
        clip,
        parameter,
        at: Time::ZERO,
    }]);
    // Стирают только показанное: окно сперва рисует выбранный ключ.
    run_frame(&Context::default(), &mut app, Vec::new(), 0.0);
    app.delete_chosen(GapPolicy::Keep);
    let left = app.document().clip(clip).expect("клип на месте");
    assert!(!left.keyframes().is_animated());
    app.delete_chosen(GapPolicy::Keep);
    assert!(app.document().clip(clip).is_some(), "стёрт клип");
    app.state.select_clip(clip);
    run_frame(&Context::default(), &mut app, Vec::new(), 0.0);
    app.delete_chosen(GapPolicy::Keep);
    assert!(app.document().clip(clip).is_none());
}

/// Набрали число и сразу щёлкнули в другое поле, выше или ниже: набранное остаётся в клипе.
#[test]
fn moving_to_another_field_keeps_the_typed_number() {
    for (typed_row, next_row) in [(1, 0), (0, 1)] {
        let mut app = EditorApp::for_tests(AppConfig::default());
        let clip = app.document().tracks()[2].clips()[0].id();
        app.state.select_clip(clip);
        let context = Context::default();
        let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
        let fields = number_field_centers(&first.shapes, &app.config);
        open_number_field(&context, &mut app, fields[typed_row], 0.1);
        let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
        open_number_field(&context, &mut app, fields[next_row], 0.6);
        let _ = run_frame(&context, &mut app, Vec::new(), 1.0);

        let style = app.document().clip(clip).unwrap().style();
        let value = [style.scale_x(), style.pos_x][typed_row];
        assert_eq!(value, 80.0, "из строки {typed_row} в строку {next_row}");
    }
}

/// Ползунок ходит в удобных пределах, а набрать можно всё, что допускает описание ручки.
#[test]
fn a_typed_number_may_go_past_the_slider_but_not_past_the_limit() {
    for (typed, expected) in [("350", 350.0), ("90000", 2_000.0)] {
        let mut app = EditorApp::for_tests(AppConfig::default());
        let clip = app.document().tracks()[2].clips()[0].id();
        app.state.select_clip(clip);
        let context = Context::default();
        let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
        let scale = number_field_centers(&first.shapes, &app.config)[0];
        open_number_field(&context, &mut app, scale, 0.1);
        let _ = run_frame(&context, &mut app, text_input(typed), 0.2);
        let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.3);
        let shown = app.document().clip(clip).unwrap().style().scale_x();
        assert_eq!(shown, expected, "набрано {typed}");
        // Показ большого числа сам его не прижимает к ползунку.
        let _ = run_frame(&context, &mut app, Vec::new(), 1.0);
        assert_eq!(
            app.document().clip(clip).unwrap().style().scale_x(),
            expected
        );
    }
}

/// Escape отменяет набор насовсем: следующий щелчок начинает с настоящего значения.
#[test]
fn escape_forgets_the_typed_number() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();
    let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let scale = number_field_centers(&first.shapes, &app.config)[0];
    open_number_field(&context, &mut app, scale, 0.1);
    let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Escape), 0.3);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.4);
    open_number_field(&context, &mut app, scale, 1.0);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 1.2);
    assert_eq!(app.document().clip(clip).unwrap().style().scale_x(), 100.0);
    assert!(!app.controller.can_undo());
}

/// Новый титр открывает инспектор с поля текста, как бы далеко ни был прокручен клип до него.
#[test]
fn a_new_title_shows_its_text_field_after_a_scrolled_clip() {
    use super::editing_tests::Window;
    use egui_kittest::kittest::Queryable as _;
    // У ползунка и числа одно имя: место строки показывает ползунок.
    let opacity = |window: &Window| {
        let role = egui::accesskit::Role::Slider;
        let slider = window.harness.get_by_role_and_label(role, "Opacity");
        slider.rect().center()
    };
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    let over = opacity(&window);
    let inside = Pos2::new(over.x, 200.0);
    window.harness.event(Event::PointerMoved(inside));
    window.harness.step();
    window.harness.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::Vec2::new(0.0, -900.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
    });
    for _ in 0..20 {
        window.harness.step();
    }
    let scrolled = opacity(&window).y;
    assert!(scrolled < over.y - 100.0, "видео прокручено");
    window.app().create_title();
    window.settle();
    let role = egui::accesskit::Role::Slider;
    let size = window.harness.get_by_role_and_label(role, "Size");
    let size = size.rect();
    assert!(size.top() > 60.0 && size.bottom() < 300.0, "{size:?}");
}
