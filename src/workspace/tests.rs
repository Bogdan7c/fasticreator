//! Тесты рабочего места окна: правила компоновки и память окна. Файл настроек и их хозяина проверяют `file_tests` и
//! `home::tests`.

// Импортируем всё из родительского модуля рабочего пространства.
use super::*;
// Импортируем размеры панелей: их считает геометрия компоновки.
use super::limits::{PanelRequest, PanelRequests, PanelSizes};
// Импортируем геометрию окна: с ней сверяются посчитанные пределы.
use crate::config::LayoutConfig;
// Импортируем типы egui, нужные кадру без окна и проверке команд окна.
use egui::{Context, Pos2, RawInput, Rect, Vec2, ViewportId};

// Собираем ввод кадра без окна: размер экрана задаёт тест.
fn input_with_window(size: Vec2) -> RawInput {
    // Экран начинается в нуле и совпадает по размеру с проверяемым окном.
    RawInput {
        // Размер проверяемого окна.
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        // Время кадра: по нему владелец решает, когда писать настройки.
        time: Some(0.0),
        // Остальной ввод пуст.
        ..RawInput::default()
    }
}

// Считаем план компоновки для окна и запрошенных размеров панелей.
fn plan_for(window: Vec2, requested: PanelRequests) -> PanelPlan {
    // Берём геометрию по умолчанию: она же используется приложением.
    plan_with_visibility(window, requested, PanelVisibility::default())
}

// Считаем план компоновки с явной видимостью панелей.
fn plan_with_visibility(
    window: Vec2,
    requested: PanelRequests,
    visible: PanelVisibility,
) -> PanelPlan {
    // Берём геометрию по умолчанию: она же используется приложением.
    PanelPlan::for_window(window, &LayoutConfig::default(), requested, visible)
}

// Отдаём запросы размеров панелей по умолчанию: пользователь ничего не двигал, везде авто-режим.
fn default_requests() -> PanelRequests {
    // Стартовые запросы приходят из памяти нового окна.
    WindowMemory::default().requested_panels()
}

// Превращаем готовые размеры в запросы «ровно столько»: так тест имитирует выбор пользователя.
fn fixed(sizes: PanelSizes) -> PanelRequests {
    // Каждая панель просит свой размер явно.
    PanelRequests {
        library: PanelRequest::Fixed(sizes.library),
        inspector: PanelRequest::Fixed(sizes.inspector),
        timeline: PanelRequest::Fixed(sizes.timeline),
    }
}

// Проверяем три размера окна из приёмки шага: центр обязан получить читаемое место.
#[test]
fn center_keeps_its_target_at_acceptance_windows() {
    // Перебираем размеры окон, на которых проверяется компоновка.
    for window in [
        // Минимальное окно.
        Vec2::new(1200.0, 640.0),
        // Типовое окно ноутбука.
        Vec2::new(1366.0, 768.0),
        // Полное окно монитора.
        Vec2::new(1920.0, 1080.0),
    ] {
        // Считаем план для стартовых размеров панелей.
        let plan = plan_for(window, default_requests());
        // Центр обязан получить не меньше целевой ширины.
        assert!(
            plan.center.x >= LayoutConfig::TARGET_CENTER_WIDTH,
            "окно {window:?}: центр {plan:?}",
        );
        // Высота центра не опускается ниже жёсткого минимума: превью не превращается в полоску.
        assert!(
            plan.center.y >= LayoutConfig::default().min_center_height,
            "окно {window:?}: центр {plan:?}",
        );
        // В высоком окне таймлайн не упирается в предел, поэтому центр получает целевую высоту.
        if window.y >= 768.0 {
            // Проверяем целевую высоту центра.
            assert!(
                plan.center.y >= LayoutConfig::TARGET_CENTER_HEIGHT,
                "окно {window:?}: центр {plan:?}",
            );
        }
    }
}

// Проверяем, что при большом окне авто-размеры панелей не урезаются пределами.
#[test]
fn wide_window_keeps_auto_panel_sizes() {
    // Окно полного монитора.
    let window = Vec2::new(1920.0, 1080.0);
    // Считаем план без ручных правок.
    let plan = plan_for(window, default_requests());
    // Панели получают ровно те размеры, которые назвал авто-режим, без урезания пределами.
    assert_eq!(
        plan.sizes,
        auto_layout::auto_panel_sizes(window, &LayoutConfig::default())
    );
}

// Проверяем узкое окно: панели уступают центру, но не исчезают.
#[test]
fn narrow_window_squeezes_panels_but_keeps_center() {
    // Берём наименьшее логическое окно из приёмки: минимум окна при масштабе 150 %.
    let window = Vec2::new(800.0, 427.0);
    // Считаем план для стартовых размеров панелей.
    let plan = plan_for(window, default_requests());
    // Центр получает не меньше четверти ширины окна: превью остаётся читаемым.
    assert!(plan.center.x >= window.x * 0.25, "{plan:?}");
    // Высота центра не опускается ниже жёсткого минимума.
    assert!(
        plan.center.y >= LayoutConfig::default().min_center_height,
        "{plan:?}"
    );
    // Панели не становятся уже своих минимумов.
    assert!(plan.sizes.library >= LayoutConfig::default().min_library_width);
    // Панель свойств тоже держит свой минимум.
    assert!(
        plan.sizes.inspector >= LayoutConfig::default().min_inspector_width,
        "{plan:?}"
    );
    // Сумма панелей и центра равна ширине окна: место не теряется и не берётся из ниоткуда.
    assert!((plan.sizes.library + plan.sizes.inspector + plan.center.x - window.x).abs() < 0.01);
}

// Проверяем запредельные запросы: панель не может занять окно целиком.
#[test]
fn huge_requested_sizes_do_not_starve_center() {
    // Просим панели шириной в несколько окон.
    let requested = fixed(PanelSizes {
        // Библиотека просит неразумно много.
        library: 5000.0,
        // Панель свойств тоже просит неразумно много.
        inspector: 5000.0,
        // Таймлайн просит неразумно много.
        timeline: 5000.0,
    });
    // Считаем план для типового окна.
    let window = Vec2::new(1366.0, 768.0);
    let plan = plan_for(window, requested);
    // Центр получает не меньше четверти ширины окна.
    assert!(plan.center.x >= window.x * 0.25, "{plan:?}");
    // Высота центра не опускается ниже жёсткого минимума.
    assert!(
        plan.center.y >= LayoutConfig::default().min_center_height,
        "{plan:?}"
    );
    // Сумма панелей и центра равна ширине окна: предел отдаёт центру настоящие точки.
    assert!((plan.sizes.library + plan.sizes.inspector + plan.center.x - window.x).abs() < 0.01);
}

// Проверяем крошечное окно: центр обязан остаться положительным при любом запросе.
#[test]
fn tiny_window_never_gives_center_a_zero_size() {
    // Перебираем размеры окон меньше минимального: так выглядит окно, сжатое масштабом.
    for window in [
        // Совсем низкое окно.
        Vec2::new(700.0, 400.0),
        // Окно, где сумма минимумов панелей больше ширины.
        Vec2::new(500.0, 320.0),
        // Предельно малый случай: окно уже суммы жёстких минимумов.
        Vec2::new(300.0, 240.0),
    ] {
        // Считаем план для запредельных запросов: проверяем именно инвариант центра.
        let plan = plan_for(
            window,
            fixed(PanelSizes {
                // Библиотека просит максимум.
                library: 4000.0,
                // Панель свойств просит максимум.
                inspector: 4000.0,
                // Таймлайн просит максимум.
                timeline: 4000.0,
            }),
        );
        // Центр не получает нулевой или отрицательный размер.
        assert!(plan.center.x > 0.0, "окно {window:?}: {plan:?}");
        // Центр не получает нулевую высоту.
        assert!(plan.center.y > 0.0, "окно {window:?}: {plan:?}");
        // Пределы панелей не вывернуты: минимум не больше максимума.
        for range in [plan.library, plan.inspector, plan.timeline] {
            // Проверяем каждый предел.
            assert!(range.min <= range.max, "окно {window:?}: {range:?}");
        }
    }
}

// Проверяем, что размер панели всегда лежит внутри её пределов: так же считает и egui.
#[test]
fn panel_sizes_stay_inside_their_ranges() {
    // Берём окно из приёмки.
    let window = Vec2::new(1200.0, 640.0);
    // Просим разные размеры панелей, в том числе меньше минимума.
    for requested in [
        // Панели просят минимум.
        fixed(PanelSizes {
            library: 10.0,
            inspector: 10.0,
            timeline: 10.0,
        }),
        // Панели просят ровно стартовые размеры.
        default_requests(),
        // Панели просят больше, чем есть в окне.
        fixed(PanelSizes {
            library: 1500.0,
            inspector: 1500.0,
            timeline: 1000.0,
        }),
    ] {
        // Считаем план для этих запросов.
        let plan = plan_for(window, requested);
        // Каждый размер лежит внутри своего предела.
        assert!(plan.library.contains(plan.sizes.library), "{plan:?}");
        // Предел панели свойств тоже удерживает размер.
        assert!(plan.inspector.contains(plan.sizes.inspector), "{plan:?}");
        // Предел таймлайна удерживает высоту.
        assert!(plan.timeline.contains(plan.sizes.timeline), "{plan:?}");
    }
}

// Проверяем, что скрытая панель отдаёт своё место центру, а соседняя панель может вырасти.
#[test]
fn hidden_panel_gives_its_place_to_the_center() {
    // Берём типовое окно.
    let window = Vec2::new(1366.0, 768.0);
    // Считаем план со всеми панелями.
    let shown = plan_for(window, default_requests());
    // Скрываем библиотеку так же, как это делает пункт меню Layout.
    let hidden = plan_with_visibility(
        // Размер окна.
        window,
        // Запрошенные размеры панелей.
        default_requests(),
        // Видимость: библиотеки нет.
        PanelVisibility {
            // Библиотека скрыта.
            library: false,
            // Панель свойств показана.
            inspector: true,
            // Таймлайн показан.
            timeline: true,
        },
    );
    // Скрытая панель не занимает места.
    assert_eq!(hidden.sizes.library, 0.0);
    // Пределы скрытой панели пусты: тянуть её некому.
    assert_eq!(hidden.library, egui::Rangef::new(0.0, 0.0));
    // Центр получил освободившееся место.
    assert!(
        hidden.center.x > shown.center.x,
        "центр не вырос: {:?} → {:?}",
        shown.center,
        hidden.center,
    );
    // Панель свойств не изменилась: её предел считается по показанным соседям.
    assert_eq!(hidden.sizes.inspector, shown.sizes.inspector);
}

// Проверяем, что обе боковые панели не могут одновременно съесть центр.
#[test]
fn both_side_panels_at_maximum_keep_center() {
    // Считаем план для окна из приёмки и предельных запросов.
    let window = Vec2::new(1200.0, 640.0);
    let plan = plan_for(
        window,
        fixed(PanelSizes {
            // Библиотека просит свой максимум.
            library: plan_for(window, default_requests()).library.max,
            // Панель свойств просит свой максимум.
            inspector: plan_for(window, default_requests()).inspector.max,
            // Таймлайн не участвует в этом расчёте.
            timeline: 200.0,
        }),
    );
    // Центр обязан сохранить целевую ширину.
    assert!(
        plan.center.x >= LayoutConfig::TARGET_CENTER_WIDTH,
        "{plan:?}"
    );
}

/// Движок своих обычных значений не держит: полки кадров он открывает с теми, что стоят в настройках.
#[test]
fn footage_is_improved_the_way_the_settings_say() {
    let mut settings = WorkspaceSettings::default();
    // На этих же значениях стоят проверки движка.
    let usual = crate::engine::shelves::FootageLooks::usual();
    assert_eq!(settings.footage_looks(), usual);
    settings.noise.frames += 1;
    settings.detail.calm += 1;
    settings.smooth_motion.shutter = 100.0;
    let chosen = settings.footage_looks();
    assert_eq!(chosen.noise.neighbours, usual.noise.neighbours + 1);
    assert_eq!(chosen.detail.calm, usual.detail.calm + 1);
    assert_eq!(chosen.smooth.shutter, 1.0);
}

// Проверяем, что новое окно не хранит размеров: панели считает авто-режим по долям окна.
#[test]
fn a_new_window_leaves_panel_sizes_to_auto_mode() {
    let memory = WindowMemory::default();
    // Ни один размер не записан: пользователь кромки не двигал.
    let sizes = [
        memory.library_width,
        memory.inspector_width,
        memory.timeline_height,
    ];
    assert_eq!(sizes, [None; 3]);
    // Расчёт компоновки получает явное «авто», а не число.
    assert_eq!(memory.requested_panels(), PanelRequests::default());
    // Панели по умолчанию показаны.
    let is_visible = |panel: &PanelId| memory.panel_visible(*panel);
    assert!(PanelId::ALL.iter().all(is_visible));
}

fn workspace() -> Workspace {
    Workspace::new(SettingsHome::in_memory())
}

/// Меняет настройки так, как это делает окно.
fn change(workspace: &mut Workspace, edit: impl FnOnce(&mut WorkspaceSettings)) {
    let home = workspace.home().clone();
    home.change_as_owner(kernel::Cause::kernel(), workspace.settings(), edit);
    workspace.catch_up();
}

// Проверяем, что размер, который выставили наши пределы, не считается выбором пользователя.
#[test]
fn sizes_clamped_by_limits_are_not_saved() {
    let mut workspace = workspace();
    // Считаем план для узкого окна: библиотека упирается в наш предел.
    let window = Vec2::new(800.0, 427.0);
    let plan = workspace.plan(window, &LayoutConfig::default());
    // Отдаём владельцу размер, который получился после нашего предела.
    workspace.observe_size(PanelId::Library, plan.sizes.library, &plan);
    // Размер панели остаётся незаданным: пользователь его не менял.
    assert_eq!(
        workspace.memory().library_width,
        None,
        "предел окна не должен затирать выбор пользователя",
    );
    // Настоящее перетаскивание кромки запоминается.
    workspace.observe_size(PanelId::Library, 300.0, &plan);
    assert_eq!(workspace.memory().library_width, Some(300.0));
}

/// Сброс компоновки возвращает размеры и видимость панелей, а не то, что человек выбрал для работы.
#[test]
fn reset_layout_touches_the_layout_only() {
    let mut workspace = workspace();
    let context = Context::default();
    change(&mut workspace, |own| own.tracking.every_frames = 9);
    workspace.toggle_panel(PanelId::Timeline);
    workspace.remember_project(std::path::Path::new("/films/a.fcreator"));
    let notes = NotesView {
        every_note: true,
        ..NotesView::default()
    };
    workspace.set_notes(notes);
    assert!(!workspace.memory().panel_visible(PanelId::Timeline));
    workspace.reset_layout(&context);
    assert!(workspace.memory().panel_visible(PanelId::Timeline));
    assert_eq!(workspace.memory().notes, notes);
    assert_eq!(workspace.recent_projects().len(), 1);
    assert_eq!(workspace.settings().tracking.every_frames, 9);
}

// Проверяем, что масштаб интерфейса доходит до egui и уменьшает минимальный размер окна.
#[test]
fn scale_reaches_egui_and_fixes_minimum_window() {
    let layout = LayoutConfig::default();
    let mut workspace = workspace();
    let context = Context::default();
    change(&mut workspace, |own| own.scale = UiScale::Percent150);
    let mut output = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        workspace.apply_scale(ui.ctx(), &layout);
    });
    // Освобождаем то, что собрал кадр.
    output.textures_delta.clear();
    // Минимальный размер окна уменьшается вместе с масштабом: иначе окно не сузить на малом экране.
    let commands = output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default();
    // Среди команд окна есть установка минимального размера.
    let expected = layout.min_window_size / UiScale::Percent150.factor();
    // Ищем команду с ожидаемым размером.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            egui::ViewportCommand::MinInnerSize(size) if (*size - expected).length() < 0.01
        )),
        "команды окна: {commands:?}",
    );
}

// Проверяем, что масштаб не применяется повторно каждый кадр.
#[test]
fn scale_is_not_reapplied_every_frame() {
    let layout = LayoutConfig::default();
    let mut workspace = workspace();
    // Создаём контекст без окна.
    let context = Context::default();
    // Первый кадр: масштаб ещё не отдан egui.
    let mut first = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Отдаём масштаб в первом кадре.
        workspace.apply_scale(ui.ctx(), &layout);
    });
    // Освобождаем то, что собрал кадр.
    first.textures_delta.clear();
    // Второй кадр: масштаб уже прежний, повторять его незачем.
    let mut second = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Просим применить тот же масштаб ещё раз.
        workspace.apply_scale(ui.ctx(), &layout);
    });
    // Освобождаем то, что собрал кадр.
    second.textures_delta.clear();
    // В первом кадре команда установки минимального размера была.
    assert!(
        first
            .viewport_output
            .get(&ViewportId::ROOT)
            .is_some_and(|viewport| !viewport.commands.is_empty()),
        "первый кадр обязан отдать масштаб окну",
    );
    // Во втором кадре команд окна нет: неизменный масштаб не переустанавливается.
    assert!(
        second
            .viewport_output
            .get(&ViewportId::ROOT)
            .is_none_or(|viewport| viewport.commands.is_empty()),
        "неизменный масштаб не должен применяться повторно",
    );
}
