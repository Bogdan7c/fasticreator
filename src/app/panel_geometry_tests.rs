//! Тесты геометрии панелей на настоящих кадрах: где панели стоят, как следуют за окном и что
//! превращает их размер в выбор пользователя.
//!
//! Кадры идут тем же путём, что окно: `EditorApp::compose` в `egui::Context::run_ui`. Проверяется
//! наблюдаемый результат (границы поверхностей в точках), а не внутренние поля: так тест поймает
//! и ошибку расчёта, и ошибку применения плана панелями.

// Импортируем всё из родительского модуля приложения.
use super::*;
// Импортируем конфиг: оправа и доли берутся из него, а не из чисел теста.
use crate::config::AppConfig;
// Импортируем оправу панелей: тест измеряет поверхности так же, как их рисует приложение.
use super::panel_chrome::{PanelMargins, surface_rect};
// Импортируем владельца настроек: имена панелей и измерение размера по оси.
use crate::workspace::{PanelId, WorkspaceAction, panel_axis_size};
// Импортируем типы кадра без окна и события ввода.
use egui::{Context, Event, Modifiers, PanelState, PointerButton, Pos2, RawInput, Rect, Vec2};

// Размер окна эталонного снимка: на нём измерена геометрия CapCut.
const REFERENCE_WINDOW: Vec2 = Vec2::new(1360.0, 780.0);

// Допуск сравнения точек: границы панелей — целые пиксели, дрожание округления не считается.
const EDGE_TOLERANCE: f32 = 0.51;

// Собираем ввод кадра для окна заданного размера.
fn input(size: Vec2, events: Vec<Event>, time: f64) -> RawInput {
    RawInput {
        // Экран начинается в нуле и совпадает с размером проверяемого окна.
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        // Время кадра: по нему egui разбирает нажатия и перетаскивание.
        time: Some(time),
        // События ввода от теста.
        events,
        // Окно в фокусе: иначе egui не выдаёт ввод.
        focused: true,
        ..RawInput::default()
    }
}

// Рисуем кадр приложения в окне заданного размера.
fn frame(context: &Context, app: &mut EditorApp, size: Vec2, events: Vec<Event>, time: f64) {
    // Кадр идёт через `compose`, как в настоящем окне.
    let mut output = context.run_ui(input(size, events, time), |ui| app.compose(ui));
    // Текстуры тесту не нужны: освобождаем их.
    output.textures_delta.clear();
}

// Поверхность панели по памяти egui: внешний прямоугольник без отступов рамки.
fn surface(context: &Context, config: &AppConfig, panel: PanelId) -> Rect {
    // Отступы выводятся из токенов так же, как в сборке кадра.
    let margins = PanelMargins::from_chrome(&config.layout.panel_chrome);
    let margin = match panel {
        PanelId::Library => margins.library,
        PanelId::Inspector => margins.inspector,
        // Во всех этих тестах инспектор показан.
        PanelId::Timeline => margins.timeline_beside(|_| true),
    };
    // Панель обязана помнить свой размер после кадра.
    let state = PanelState::load(context, panel.panel_id()).expect("панель показана в кадре");
    surface_rect(state.outer_rect, margin)
}

// Нажатие или отпускание основной кнопки мыши в точке.
fn primary_button(at: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(at),
        Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

// Проверяем, что границы сходятся с точностью до округления в пикселе.
fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= EDGE_TOLERANCE,
        "{what}: получили {actual}, ожидали {expected}"
    );
}

// Панели стоят там же, где у эталона при окне 1360×780: замеры эталона лежат в
// docs/ui-parity-measurements.md. Ширины и доли — эталонные, шапка у нас выше на 8 точек.
#[test]
fn panels_sit_at_reference_positions_in_the_reference_window() {
    let config = AppConfig::default();
    let mut app = EditorApp::for_tests(config.clone());
    let context = Context::default();
    frame(&context, &mut app, REFERENCE_WINDOW, Vec::new(), 0.0);

    // Библиотека: x 9..407 (398), верхняя зона y 44..435 (391).
    let library = surface(&context, &config, PanelId::Library);
    assert_close(library.left(), 9.0, "библиотека, левая граница");
    assert_close(library.right(), 407.0, "библиотека, правая граница");
    assert_close(library.top(), 44.0, "библиотека, верх");
    assert_close(library.bottom(), 435.0, "библиотека, низ");

    // Инспектор: x 983..1351 (368), зазор до превью 7.
    let inspector = surface(&context, &config, PanelId::Inspector);
    assert_close(inspector.left(), 983.0, "инспектор, левая граница");
    assert_close(inspector.right(), 1351.0, "инспектор, правая граница");

    // Таймлайн: сверху зазор 6 до верхней зоны, по бокам отступ окна.
    let timeline = surface(&context, &config, PanelId::Timeline);
    assert_close(timeline.top(), 441.0, "таймлайн, верх");
    assert_close(timeline.left(), 9.0, "таймлайн, левая граница");
    assert_close(timeline.right(), 976.0, "таймлайн, правая граница");
    // Инспектор стоит рядом с таймлайном во всю высоту.
    assert_close(inspector.top(), 44.0, "инспектор, верх");
    assert_close(inspector.bottom(), timeline.bottom(), "инспектор, низ");
    // Служебной полосы в эталоне нет: это намеренное отличие, платит за неё только таймлайн.
    assert_close(
        timeline.bottom(),
        REFERENCE_WINDOW.y - config.layout.status_bar_height,
        "таймлайн, низ над служебной полосой",
    );
}

// В самом маленьком окне содержимое прокручивается, а не раздвигает панели друг на друга.
#[test]
fn panels_do_not_overlap_in_the_smallest_window() {
    let config = AppConfig::default();
    let mut app = EditorApp::for_tests(config.clone());
    let context = Context::default();
    // Столько точек остаётся от окна 1200×640 при масштабе экрана 150%.
    let small = Vec2::new(800.0, 427.0);
    for tab in crate::library::LibraryTab::ALL {
        app.state.library.select_tab(tab);
        for step in 0..3 {
            frame(&context, &mut app, small, Vec::new(), f64::from(step) * 0.1);
        }
        let timeline = surface(&context, &config, PanelId::Timeline);
        let library = surface(&context, &config, PanelId::Library);
        let inspector = surface(&context, &config, PanelId::Inspector);
        assert!(library.bottom() <= timeline.top(), "{tab:?}: {library:?}");
        assert!(
            timeline.right() <= inspector.left(),
            "{tab:?}: {inspector:?}"
        );
        assert!(timeline.width() > 300.0, "{tab:?}: {timeline:?}");
    }
}

// Авто-панели следуют за окном и не превращаются в «выбор пользователя» сами по себе:
// иначе первый же ресайз навсегда заморозил бы размеры старого окна.
#[test]
fn auto_panels_follow_the_window_and_stay_auto() {
    let config = AppConfig::default();
    let mut app = EditorApp::for_tests(config.clone());
    let context = Context::default();
    frame(&context, &mut app, REFERENCE_WINDOW, Vec::new(), 0.0);
    // Окно вырастает до 1920×1080: размеры должны пересчитаться по долям.
    let large = Vec2::new(1920.0, 1080.0);
    frame(&context, &mut app, large, Vec::new(), 0.1);
    // Ещё один кадр: сброс размера у egui применяется со следующего кадра.
    frame(&context, &mut app, large, Vec::new(), 0.2);

    let library = surface(&context, &config, PanelId::Library);
    // Замеры эталона в 1920×1080: библиотека 565, инспектор 525.
    assert_close(library.width(), 565.0, "ширина библиотеки в 1920×1080");
    let inspector = surface(&context, &config, PanelId::Inspector);
    assert_close(inspector.width(), 525.0, "ширина инспектора в 1920×1080");
    // Ничего не запомнилось как выбор пользователя: размеры остались авто-режимом.
    let settings = app.workspace().settings();
    assert_eq!(
        settings.library_width, None,
        "ресайз окна не выбор пользователя"
    );
    assert_eq!(settings.inspector_width, None);
    assert_eq!(settings.timeline_height, None);
}

// Перетаскивание кромки в зазоре — это выбор пользователя: размер запоминается, переживает ресайз
// окна, а «Reset layout» возвращает панель в авто-режим.
#[test]
fn dragging_the_library_edge_is_remembered_and_reset_returns_auto_mode() {
    let config = AppConfig::default();
    let mut app = EditorApp::for_tests(config.clone());
    let context = Context::default();
    frame(&context, &mut app, REFERENCE_WINDOW, Vec::new(), 0.0);

    // Пользователь хватает кромку в зазоре между библиотекой и превью: это видимая полоска фона,
    // а ручка egui лежит на её внешнем крае и перекрывается превью, которое рисуется позже.
    let gutter = config.layout.panel_chrome.gutter_x;
    let outer_edge = surface(&context, &config, PanelId::Library).right() + gutter / 2.0;
    let grab = Pos2::new(outer_edge, 300.0);
    frame(
        &context,
        &mut app,
        REFERENCE_WINDOW,
        primary_button(grab, true),
        0.1,
    );
    let moved = Pos2::new(outer_edge + 80.0, 300.0);
    frame(
        &context,
        &mut app,
        REFERENCE_WINDOW,
        vec![Event::PointerMoved(moved)],
        0.2,
    );
    frame(
        &context,
        &mut app,
        REFERENCE_WINDOW,
        primary_button(moved, false),
        0.3,
    );
    frame(&context, &mut app, REFERENCE_WINDOW, Vec::new(), 0.4);

    // Панель стала шире, и это запомнено как явный размер пользователя.
    let dragged = app
        .workspace()
        .settings()
        .library_width
        .expect("перетаскивание переводит библиотеку из авто-режима в заданный размер");
    assert!(
        dragged > outer_edge + 40.0,
        "библиотека не выросла: {dragged}"
    );
    // Остальные панели по-прежнему авто: пользователь их не трогал.
    assert_eq!(app.workspace().settings().inspector_width, None);

    // Ресайз окна не затирает выбор пользователя.
    let larger = Vec2::new(1600.0, 900.0);
    frame(&context, &mut app, larger, Vec::new(), 0.5);
    frame(&context, &mut app, larger, Vec::new(), 0.6);
    let after_resize = PanelState::load(&context, PanelId::Library.panel_id())
        .map(|state| panel_axis_size(&state, PanelId::Library))
        .expect("панель помнит размер");
    assert_close(
        after_resize,
        dragged,
        "размер пользователя после ресайза окна",
    );

    // «Reset layout» снова отдаёт панель авто-режиму.
    let mut output = context.run_ui(input(larger, Vec::new(), 0.7), |ui| {
        app.workspace
            .apply(WorkspaceAction::ResetLayout, ui.ctx(), &config.layout);
    });
    output.textures_delta.clear();
    assert_eq!(app.workspace().settings().library_width, None);
}
