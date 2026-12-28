//! Тесты компоновки окна: размеры панелей, прокрутка инспектора и масштаб интерфейса.
//!
//! Тесты идут тем же путём, что настоящее окно: `EditorApp::compose` в `egui::Context::run_ui`
//! с разными размерами окна. Проверяется наблюдаемое поведение: панели влезают, таймлайн тянется,
//! длинный инспектор прокручивается, скрытая панель освобождает место, масштаб доходит до окна.

// Импортируем всё из родительского модуля приложения.
use super::{editing_tests::Window, *};
// Импортируем настройки рабочего пространства и их действия.
use crate::workspace::{PanelId, UiScale, WorkspaceAction};
// Импортируем типы кадра без окна и события ввода.
use egui::{
    Context, Event, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, TouchPhase, Vec2,
    ViewportCommand, ViewportId,
};
use egui_kittest::kittest::Queryable as _;
// Импортируем конфиг: из него берутся размеры панелей и шапки.
use crate::config::AppConfig;

// Подписи зон: они доказывают, что каждая панель нарисовалась.
const ZONE_MARKERS: [&str; 5] = [
    // Имя проекта в шапке.
    "Untitled",
    // Кнопка ввоза файлов в библиотеке.
    "Import",
    // Кнопка в шапке просмотра. Название «Player» в самом узком окне уступает место кнопкам.
    "Compare",
    // Часы таймлайна над заголовками дорожек. Имена дорожек сюда не годятся: в самом низком окне
    // дорожка с именем видна лишь верхним краем.
    "00:00:00",
    // Версия макета в служебной полосе.
    "Fasticreator 0.1",
];

// Собираем ввод кадра для окна заданного размера.
fn input_with_window(size: Vec2, events: Vec<Event>, time: f64) -> RawInput {
    // Экран начинается в нуле и совпадает по размеру с проверяемым окном.
    RawInput {
        // Размер проверяемого окна.
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        // Время кадра: по нему egui считает анимации и разбирает нажатия.
        time: Some(time),
        // События ввода от теста.
        events,
        // Окно в фокусе.
        focused: true,
        // Остальной ввод пуст.
        ..RawInput::default()
    }
}

// Рисуем кадр в окне заданного размера и собираем подписи вместе с их местом.
fn frame_texts(
    // Контекст egui: он один на все кадры теста.
    context: &Context,
    // Приложение: кадр рисуется его сборкой панелей.
    app: &mut EditorApp,
    // Размер окна.
    size: Vec2,
    // События ввода кадра.
    events: Vec<Event>,
    // Время кадра.
    time: f64,
) -> Vec<(String, Pos2)> {
    // Рисуем кадр и получаем его фигуры.
    let mut output = context.run_ui(input_with_window(size, events, time), |ui| app.compose(ui));
    // Освобождаем то, что собрал кадр: тест не загружает текстуры шрифтов.
    output.textures_delta.clear();
    // Собираем подписи фигур вместе с их местом.
    let mut texts = Vec::new();
    // Панели вкладывают свои фигуры в общий список кадра.
    for clipped in &output.shapes {
        // Разбираем фигуру: текстовые фигуры несут подпись и точку начала.
        if let egui::Shape::Text(text) = &clipped.shape {
            // Запоминаем подпись и место её начала.
            texts.push((text.galley.text().to_string(), text.pos));
        }
    }
    // Отдаём собранные подписи.
    texts
}

// Проверяем, что подпись нарисована в кадре.
fn has_text(texts: &[(String, Pos2)], marker: &str) -> bool {
    // Ищем точное совпадение подписи.
    texts.iter().any(|(text, _)| text == marker)
}

// Собираем размер окна в точках.
fn window(width: f32, height: f32) -> Vec2 {
    // Размер окна в точках интерфейса.
    Vec2::new(width, height)
}

// Проверяем, что все зоны рисуются при размерах окна из приёмки шага.
// Сюда же входит наименьшее логическое окно: минимум окна при масштабе 150 %.
#[test]
fn every_zone_draws_at_every_acceptance_window_size() {
    // Перебираем размеры окон из приёмки.
    for size in [
        // Минимальное окно из конфига.
        window(1200.0, 640.0),
        // Типовое окно ноутбука.
        window(1366.0, 768.0),
        // Полное окно монитора.
        window(1920.0, 1080.0),
        // Наименьшее логическое окно: минимум окна при масштабе 150 %.
        window(800.0, 427.0),
    ] {
        // Контекст один на кадр: состояние панелей живёт в нём.
        let context = Context::default();
        // Открываем приложение с эталонным набором данных.
        let mut app = EditorApp::for_tests(AppConfig::default());
        // Рисуем первый кадр: панели занимают свои места.
        let first = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
        // Рисуем второй кадр: размеры панелей уже известны egui.
        let second = frame_texts(&context, &mut app, size, Vec::new(), 0.05);
        // Каждая зона обязана нарисоваться на обоих кадрах.
        for marker in ZONE_MARKERS {
            // Проверяем первый кадр.
            assert!(
                has_text(&first, marker),
                "окно {size:?}: первый кадр потерял подпись {marker:?}",
            );
            // Проверяем второй кадр: размеры панелей устоялись.
            assert!(
                has_text(&second, marker),
                "окно {size:?}: второй кадр потерял подпись {marker:?}",
            );
        }
        // Центр обязан получить положительный размер: считаем план для этого окна.
        let plan = app.workspace().plan(size, &AppConfig::default().layout);
        // Ширина центра больше нуля.
        assert!(plan.center.x > 0.0, "окно {size:?}: {plan:?}");
        // Высота центра больше нуля.
        assert!(plan.center.y > 0.0, "окно {size:?}: {plan:?}");
    }
}

// Проверяем, что таймлайн тянется за верхнюю кромку и запоминает новый размер.
#[test]
fn timeline_stretches_and_remembers_its_size() {
    // Размер окна: минимальное окно из приёмки.
    let size = window(1200.0, 640.0);
    // Контекст один на все кадры: в нём живёт состояние перетаскивания.
    let context = Context::default();
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Рисуем кадр: панели занимают свои места.
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
    // Верхняя кромка таймлайна: от низа окна отнимаем служебную полосу и высоту таймлайна.
    let layout = AppConfig::default().layout;
    // Высота таймлайна до перетаскивания.
    // До правки размер авто: берём тот, что панель получила от плана, а не из настроек.
    let before = egui::PanelState::load(&context, PanelId::Timeline.panel_id())
        .expect("таймлайн обязан помнить свой размер")
        .size()
        .y;
    // Положение верхней кромки таймлайна по вертикали.
    let edge_y = size.y - layout.status_bar_height - before;
    // Точка на кромке: по горизонтали берём середину окна.
    let at = Pos2::new(size.x / 2.0, edge_y);
    // Нажимаем на кромку: панель начинает перетаскивание.
    let _ = frame_texts(&context, &mut app, size, pointer(at, true), 0.05);
    // Ведём кромку вверх: таймлайн становится выше.
    let moved = Pos2::new(size.x / 2.0, edge_y - 60.0);
    // Кадры перетаскивания: egui ждёт движения после нажатия.
    let _ = frame_texts(
        &context,
        &mut app,
        size,
        vec![Event::PointerMoved(moved)],
        0.1,
    );
    // Кадр с отпусканием кнопки: размер панели запоминается.
    let _ = frame_texts(&context, &mut app, size, pointer(moved, false), 0.15);
    // Кадр после перетаскивания: владелец настроек замечает новый размер.
    let after_frame = frame_texts(&context, &mut app, size, Vec::new(), 0.2);
    // Размер панели вырос: кромку действительно тянули.
    let after = egui::PanelState::load(&context, PanelId::Timeline.panel_id())
        .expect("таймлайн обязан помнить свой размер")
        .size()
        .y;
    // Таймлайн стал выше прежнего.
    assert!(
        after > before,
        "высота таймлайна не выросла: {before} → {after}"
    );
    // Новый размер попал в настройки рабочего пространства: следующий запуск начнётся с него.
    let remembered = app
        .workspace()
        .memory()
        .timeline_height
        .expect("правка пользователя переводит таймлайн из авто-режима в заданный размер");
    // Сверяем запомненный размер с настоящим.
    assert!(
        (remembered - after).abs() < 1.0,
        "размер таймлайна не запомнен: {remembered} вместо {after}",
    );
    // Центр после растягивания таймлайна остаётся положительным.
    let plan = app.workspace().plan(size, &layout);
    // Проверяем высоту центра.
    assert!(plan.center.y > 0.0, "{plan:?}");
    // Кадр после перетаскивания по-прежнему рисует все зоны.
    for marker in ZONE_MARKERS {
        // Проверяем подписи кадра.
        assert!(
            has_text(&after_frame, marker),
            "после перетаскивания пропала подпись {marker:?}",
        );
    }
}

// Собираем события нажатия или отпускания кнопки мыши в точке.
fn pointer(at: Pos2, pressed: bool) -> Vec<Event> {
    // Собираем движение курсора и нажатие кнопки.
    vec![
        // Курсор встаёт в точку.
        Event::PointerMoved(at),
        // Основная кнопка мыши нажимается или отпускается.
        Event::PointerButton {
            // Точка нажатия и отпускания.
            pos: at,
            // Основная кнопка мыши.
            button: egui::PointerButton::Primary,
            // Нажатие или отпускание.
            pressed,
            // Модификаторы не участвуют.
            modifiers: Modifiers::default(),
        },
    ]
}

// Проверяем, что длинный инспектор прокручивается колесом мыши.
#[test]
fn inspector_scrolls_its_long_content() {
    // Размер окна: минимальное окно из приёмки — в нём инспектор заведомо короче содержимого.
    let size = window(1200.0, 640.0);
    // Контекст один на все кадры: в нём живёт положение прокрутки.
    let context = Context::default();
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем его: без выделения инспектор показывает короткую заглушку.
    app.state.select_clip(video_clip);
    // Рисуем кадр: содержимое инспектора разложено.
    let before = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
    // Точка над инспектором: правая панель занимает край окна.
    let over_inspector = Pos2::new(size.x - 150.0, 200.0);
    // Прокручиваем колесо вниз: содержимое должно сдвинуться.
    let wheel = vec![
        // Курсор встаёт над инспектором.
        Event::PointerMoved(over_inspector),
        // Колесо мыши двигает содержимое.
        Event::MouseWheel {
            // Колесо сообщает точки прокрутки.
            unit: MouseWheelUnit::Point,
            // Отрицательное смещение сдвигает содержимое вверх: открываются нижние строки свойств.
            delta: Vec2::new(0.0, -120.0),
            // Колесо сообщает про движение, а не про начало или конец жеста.
            phase: TouchPhase::Move,
            // Модификаторы не участвуют.
            modifiers: Modifiers::default(),
        },
    ];
    // Кадры после прокрутки: egui доводит плавное смещение до конца.
    let _ = frame_texts(&context, &mut app, size, wheel, 0.05);
    // Ждём окончания плавной прокрутки.
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.1);
    // Собираем подписи после прокрутки.
    let after = frame_texts(&context, &mut app, size, Vec::new(), 0.2);
    // Содержимое инспектора сдвинулось: строки свойств поменяли место.
    assert_ne!(
        before, after,
        "колесо мыши не сдвинуло содержимое инспектора",
    );
    // Сдвиг коснулся именно инспектора: подписи других зон остались на месте.
    for marker in ["Untitled", "Player", "Fasticreator 0.1"] {
        // Ищем подпись до прокрутки.
        let was = before.iter().find(|(text, _)| text == marker);
        // Ищем ту же подпись после прокрутки.
        let now = after.iter().find(|(text, _)| text == marker);
        // Подпись осталась в кадре.
        let (Some((_, was_at)), Some((_, now_at))) = (was, now) else {
            // Пропавшая подпись означает, что прокрутка тронула не инспектор.
            panic!("прокрутка убрала подпись {marker:?}");
        };
        // Подпись другой зоны не сдвинулась: округление координат допускаем до точки.
        assert!(
            (*was_at - *now_at).length() <= 1.0,
            "прокрутка сдвинула не инспектор, а {marker:?}: {was_at:?} → {now_at:?}",
        );
    }
}

// Проверяем, что скрытие панели освобождает место, а показ возвращает её на место.
#[test]
fn hiding_the_library_frees_its_place() {
    // Размер окна: типовое окно.
    let size = window(1366.0, 768.0);
    // Контекст один на все кадры.
    let context = Context::default();
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Настройки рабочего пространства меняет только их владелец.
    let layout = AppConfig::default().layout;
    // Ширина центра до скрытия панели.
    let center_before = app.workspace().plan(size, &layout).center.x;
    // Рисуем кадр: панели занимают свои места.
    let before = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
    // Библиотека нарисована.
    assert!(has_text(&before, "Import"), "библиотека не нарисовалась");
    // Скрываем библиотеку так же, как это делает пункт меню Layout.
    let hidden = frame_texts_toggled(&context, &mut app, size, PanelId::Library);
    // Библиотеки в кадре больше нет.
    assert!(
        !has_text(&hidden, "Import"),
        "скрытая библиотека продолжает рисоваться",
    );
    // Остальные зоны остались на месте.
    for marker in ["Untitled", "Player", "Cover", "Fasticreator 0.1"] {
        // Проверяем каждую подпись.
        assert!(
            has_text(&hidden, marker),
            "скрытие панели убрало {marker:?}"
        );
    }
    // Центр получил больше места: скрытая панель его освободила.
    let center_hidden = app.workspace().plan(size, &layout).center.x;
    // Сравниваем ширину центра.
    assert!(
        center_hidden > center_before,
        "центр не вырос: {center_before} → {center_hidden}",
    );
    // Показываем библиотеку обратно: панель возвращается.
    let shown = frame_texts_toggled(&context, &mut app, size, PanelId::Library);
    // Библиотека снова нарисована.
    assert!(has_text(&shown, "Import"), "панель не вернулась на место");
    // Размеры панели вернулись к прежним.
    let center_shown = app.workspace().plan(size, &layout).center.x;
    // Сравниваем ширину центра с исходной.
    assert!(
        (center_shown - center_before).abs() < 1.0,
        "центр не вернулся к прежнему размеру: {center_before} → {center_shown}",
    );
}

// Рисуем кадр, в котором панель переключают действием меню Layout.
fn frame_texts_toggled(
    // Контекст egui.
    context: &Context,
    // Приложение.
    app: &mut EditorApp,
    // Размер окна.
    size: Vec2,
    // Панель, которую переключаем.
    panel: PanelId,
) -> Vec<(String, Pos2)> {
    // Рисуем кадр и получаем его фигуры.
    let mut output = context.run_ui(input_with_window(size, Vec::new(), 0.1), |ui| {
        // Переключаем панель тем же действием, что и меню Layout.
        app.apply_workspace_action(WorkspaceAction::TogglePanel(panel), ui.ctx());
        // Собираем кадр после правки настроек.
        app.compose(ui);
    });
    // Освобождаем то, что собрал кадр: тест не загружает текстуры шрифтов.
    output.textures_delta.clear();
    // Собираем подписи фигур вместе с их местом.
    let mut texts = Vec::new();
    // Обходим фигуры кадра.
    for clipped in &output.shapes {
        // Разбираем текстовые фигуры.
        if let egui::Shape::Text(text) = &clipped.shape {
            // Запоминаем подпись и место её начала.
            texts.push((text.galley.text().to_string(), text.pos));
        }
    }
    // Отдаём подписи кадра.
    texts
}

// Проверяем, что выбранный масштаб интерфейса доходит до окна.
#[test]
fn ui_scale_reaches_the_window() {
    // Размер окна: типовое окно.
    let size = window(1366.0, 768.0);
    // Контекст один на все кадры.
    let context = Context::default();
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Рисуем кадр: масштаб системный.
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
    // Выбираем полуторный масштаб действием меню Layout.
    let mut output = context.run_ui(input_with_window(size, Vec::new(), 0.05), |ui| {
        // Действие меню: масштаб интерфейса.
        app.apply_workspace_action(WorkspaceAction::SetScale(UiScale::Percent150), ui.ctx());
        // Собираем кадр: владелец настроек отдаёт масштаб окну.
        app.compose(ui);
    });
    // Освобождаем то, что собрал кадр.
    output.textures_delta.clear();
    // Собираем команды окна: владелец настроек согласует с масштабом минимальный размер окна.
    let commands = output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default();
    // Ожидаемый минимальный размер окна при полуторном масштабе.
    let expected = AppConfig::default().layout.min_window_size / UiScale::Percent150.factor();
    // Среди команд окна есть установка минимального размера.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            ViewportCommand::MinInnerSize(size) if (*size - expected).length() < 0.01
        )),
        "команды окна: {commands:?}",
    );
    // Следующий кадр применяет масштаб: egui обновляет его в конце кадра.
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.1);
    // Масштаб окна равен выбранному.
    assert!(
        (context.zoom_factor() - UiScale::Percent150.factor()).abs() < 0.001,
        "масштаб окна: {}",
        context.zoom_factor(),
    );
    // Настройки рабочего пространства помнят выбранный масштаб.
    assert_eq!(app.workspace().settings().scale, UiScale::Percent150);
}

// Проверяем, что содержимое панелей не растягивает их сверх плана компоновки.
// Раньше широкая строка вкладок раздвигала инспектор и отнимала место у центра.
#[test]
fn panel_content_does_not_widen_the_panels() {
    // Размер окна: минимальное окно из приёмки, где строкам вкладок тесно.
    let size = window(1200.0, 640.0);
    // Контекст один на кадр: в нём egui помнит размеры панелей.
    let context = Context::default();
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки: без выделения инспектор показывает короткую заглушку.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем его: инспектор рисует все строки свойств.
    app.state.select_clip(video_clip);
    // Рисуем два кадра: первый раскладывает панели, второй показывает устоявшиеся размеры.
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.0);
    let _ = frame_texts(&context, &mut app, size, Vec::new(), 0.05);
    // Считаем план компоновки для этого окна.
    let plan = app.workspace().plan(size, &AppConfig::default().layout);
    // Размер библиотеки из памяти egui.
    let library = egui::PanelState::load(&context, PanelId::Library.panel_id())
        .expect("библиотека помнит свой размер")
        .size()
        .x;
    // Размер панели свойств из памяти egui.
    let inspector = egui::PanelState::load(&context, PanelId::Inspector.panel_id())
        .expect("инспектор помнит свой размер")
        .size()
        .x;
    // Панели занимают ровно столько, сколько отвёл им план: содержимое их не раздвигает.
    assert!(
        (library - plan.sizes.library).abs() < 0.01,
        "библиотека {library} вместо {}",
        plan.sizes.library,
    );
    // Проверяем ширину панели свойств.
    assert!(
        (inspector - plan.sizes.inspector).abs() < 0.01,
        "инспектор {inspector} вместо {}",
        plan.sizes.inspector,
    );
    // Центр получил всё, что осталось: строка вкладок не отняла у него место.
    assert_eq!(
        plan.center.x,
        size.x - library - inspector,
        "центр не совпал с остатком окна",
    );
}

/// Длинное сообщение не наезжает на соседей: его обрезают, а целиком оно в подсказке.
#[test]
fn a_long_notice_stays_between_its_neighbours() {
    let mut window = Window::new();
    let long = "The settings file has a mistake. ".repeat(12);
    window
        .app()
        .state
        .notify_with(long.trim(), "131:6: key with no value");
    window.settle();
    let notice = window.harness.get_by_label(long.trim());
    let version = window.harness.get_by_label("Fasticreator 0.1");
    let (shown, next) = (notice.rect(), version.rect());
    assert!(
        shown.right() < next.left(),
        "{shown:?} наезжает на {next:?}"
    );
    assert!(shown.width() > 200.0, "места ей всё же дали: {shown:?}");
    notice.hover();
    window.harness.run_steps(40);
    let is_told = |text: &str| window.harness.query_all_by_label_contains(text).count() > 0;
    assert!(is_told("131:6: key with no value"));
}
