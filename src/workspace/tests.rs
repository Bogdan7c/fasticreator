//! Тесты рабочего пространства: правила компоновки, файл настроек и владелец этих настроек.
//!
//! Тесты идут без окна: правила компоновки — это числа, а чтение и запись проверяются
//! на настоящем файле во временном каталоге. Так проверяется поведение, а не устройство кода:
//! «центр не остаётся нулевым», «чужой файл не применяется», «правка уходит на диск один раз».

// Импортируем всё из родительского модуля рабочего пространства.
use super::*;
// Импортируем размеры панелей: их считает геометрия компоновки.
use super::limits::{PanelRequest, PanelRequests, PanelSizes};
// Импортируем геометрию окна: с ней сверяются посчитанные пределы.
use crate::config::LayoutConfig;
// Импортируем временный каталог тестов.
use crate::test_support::TempDir;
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
    // Стартовые запросы приходят из настроек по умолчанию.
    WorkspaceSettings::default().requested_panels()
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

// Проверяем, что стартовые настройки не хранят размеров: панели считает авто-режим по долям окна.
#[test]
fn settings_defaults_leave_panel_sizes_to_auto_mode() {
    // Собираем настройки по умолчанию.
    let settings = WorkspaceSettings::from_layout(&LayoutConfig::default());
    // Ни один размер не записан: пользователь кромки не двигал.
    assert_eq!(settings.library_width, None);
    assert_eq!(settings.inspector_width, None);
    assert_eq!(settings.timeline_height, None);
    // Расчёт компоновки получает явное «авто», а не число.
    assert_eq!(settings.requested_panels(), PanelRequests::default());
    // Панели по умолчанию показаны.
    assert!(
        PanelId::ALL
            .iter()
            .all(|panel| settings.panel_visible(*panel))
    );
}

#[test]
fn recent_projects_survive_a_restart() {
    let directory = TempDir::new("workspace-recent");
    let store = WorkspaceStore::at(directory.file(store::FILE_NAME));
    let mut expected = WorkspaceSettings::default();
    expected.recent.keep = 3;
    expected
        .recent
        .note(std::path::Path::new("/films/a.fcreator"));
    store.save(&expected).expect("настройки пишутся");
    assert_eq!(
        store.load(&LayoutConfig::default()),
        LoadOutcome::Loaded(expected)
    );
}

// Проверяем круг «запись — чтение»: настройки возвращаются теми же.
#[test]
fn settings_survive_a_round_trip() {
    // Готовим временный каталог: настоящий файл настроек тест не трогает.
    let directory = TempDir::new("workspace-round-trip");
    // Берём место файла настроек внутри временного каталога.
    let store = WorkspaceStore::at(directory.file(store::FILE_NAME));
    // Берём изменённые настройки: их и проверяем после чтения.
    let expected = WorkspaceSettings {
        // Размеры панелей и таймлайн изменены пользователем.
        library_width: Some(404.0),
        // Ширина панели свойств.
        inspector_width: Some(288.0),
        // Высота таймлайна.
        timeline_height: Some(210.0),
        // Библиотека скрыта.
        library_visible: false,
        // Выбран увеличенный масштаб.
        scale: UiScale::Percent125,
        // Остальные поля остаются стартовыми.
        ..WorkspaceSettings::default()
    };
    // Пишем настройки на диск.
    store
        .save(&expected)
        .expect("запись настроек должна удаться");
    // Читаем файл обратно тем же местом.
    let outcome = store.load(&LayoutConfig::default());
    // Сверяем прочитанные настройки с записанными.
    assert_eq!(outcome, LoadOutcome::Loaded(expected));
}

// Проверяем, что файл настроек читается глазами: в нём есть заголовок и версия.
#[test]
fn written_file_is_readable_for_a_human() {
    // Собираем текст файла из стартовых настроек.
    let text = store::encode(&WorkspaceSettings::default()).expect("настройки должны собираться");
    // Заголовок объясняет, что это за файл.
    assert!(text.starts_with("# Настройки рабочего пространства Fasticreator"));
    // Версия формата записана отдельным ключом.
    assert!(text.contains("version = 2"));
    // Авто-режим ничего не пишет: иначе чужая геометрия снова стала бы «выбором пользователя».
    assert!(!text.contains("library_width"));
    assert!(!text.contains("inspector_width"));
    assert!(!text.contains("timeline_height"));
    // Масштаб по умолчанию записан словом.
    assert!(text.contains("scale = \"system\""));
}

// Проверяем, что файл чужой версии отвергается отдельной причиной.
#[test]
fn future_version_is_rejected() {
    // Текст файла с версией, которой приложение не знает.
    let text = "version = 99\n";
    // Разбор обязан отказать с причиной про версию.
    assert_eq!(
        store::decode(text),
        Err(WorkspaceError::UnsupportedVersion {
            found: 99,
            supported: settings::WORKSPACE_FORMAT_VERSION,
        })
    );
}

// Проверяем, что опечатка в ключе не проходит молча: иначе файл выглядел бы принятым.
#[test]
fn unknown_key_is_rejected() {
    // Текст файла с лишним ключом вместо настоящего.
    let text = "version = 2\nlibrary_widht = 500.0\n";
    // Разбор обязан отказать.
    let error = store::decode(text).expect_err("незнакомый ключ обязан отвергаться");
    // Причина отказа — повреждённый текст.
    assert!(matches!(error, WorkspaceError::Malformed { .. }));
}

// Проверяем, что бессмысленный размер панели отвергается с именем поля.
#[test]
fn impossible_size_is_rejected() {
    // Текст файла с нулевой шириной панели свойств.
    let text = "version = 2\ninspector_width = 0.0\n";
    // Разбор обязан назвать именно это поле.
    assert_eq!(
        store::decode(text),
        Err(WorkspaceError::Value {
            key: "inspector_width"
        })
    );
}

// Проверяем, что отсутствие файла — не ошибка, а обычный первый запуск.
#[test]
fn missing_file_means_defaults() {
    // Готовим временный каталог без файла настроек.
    let directory = TempDir::new("workspace-missing");
    // Берём путь, по которому файла заведомо нет.
    let store = WorkspaceStore::at(directory.file("absent.toml"));
    // Берём геометрию по умолчанию.
    let layout = LayoutConfig::default();
    // Ожидаем исход «файла нет» со стартовыми значениями и без жалобы.
    assert_eq!(
        store.load(&layout),
        LoadOutcome::Missing(WorkspaceSettings::from_layout(&layout))
    );
    // Владелец настроек молчит: первый запуск не повод показывать ошибку.
    assert!(
        Workspace::load(store, &layout)
            .take_new_complaint()
            .is_none()
    );
}

// Проверяем, что повреждённый файл не применяется и объясняет причину.
#[test]
fn broken_file_falls_back_to_defaults_with_a_reason() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-broken");
    // Берём путь файла настроек.
    let path = directory.file(store::FILE_NAME);
    // Пишем текст, который не разбирается как TOML.
    std::fs::write(&path, "version = ").expect("файл должен записаться");
    // Читаем настройки тем же местом.
    let layout = LayoutConfig::default();
    // Владелец настроек обязан сообщить причину.
    let mut workspace = Workspace::load(WorkspaceStore::at(path), &layout);
    // Настройки остаются стартовыми: частично прочитанный файл компоновкой не становится.
    assert_eq!(
        workspace.settings(),
        &WorkspaceSettings::from_layout(&layout)
    );
    // Причина отказа — повреждённый текст: интерфейс покажет её словами.
    assert!(matches!(
        workspace.take_new_complaint(),
        Some(WorkspaceError::Malformed { .. })
    ));
}

// Проверяем, что место повреждения указывает на настоящую строку файла.
#[test]
fn malformed_error_names_the_line() {
    // Текст с ошибкой во второй строке: незнакомое значение масштаба.
    let text = "version = 1\nscale = \"сто двадцать пять\"\n";
    // Разбираем текст.
    let error = store::decode(text).expect_err("незнакомый масштаб обязан отвергаться");
    // Проверяем причину и место отказа.
    match error {
        // Ждём повреждённый текст с номером строки.
        WorkspaceError::Malformed { line, .. } => assert_eq!(line, 2),
        // Любая другая причина означает, что проверка не сработала.
        other => panic!("ожидалась причина про повреждённый текст, получено {other:?}"),
    }
}

// Проверяем, что отказ записи виден: настройки не считаются сохранёнными молча.
#[test]
fn write_failure_is_reported() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-write-failure");
    // Создаём файл там, где ожидается каталог настроек: запись в него невозможна.
    let blocker = directory.file("blocker");
    // Пишем в этот файл немного данных.
    std::fs::write(&blocker, b"not a directory").expect("файл должен записаться");
    // Место настроек — файл внутри этого файла: каталог создать нельзя.
    let store = WorkspaceStore::at(blocker.join(store::FILE_NAME));
    // Собираем владельца настроек без чтения файла.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(store, &layout);
    // Просим сохранить компоновку через меню.
    let mut output = Context::default().run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Действие «свернуть панель» меняет настройки и ставит их в очередь на запись.
        workspace.apply(
            WorkspaceAction::TogglePanel(PanelId::Library),
            ui.ctx(),
            &layout,
        );
    });
    // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
    output.textures_delta.clear();
    // Задержка перед записью истекает: правка уходит на диск и терпит отказ.
    workspace.tick(WRITE_DELAY_SECONDS + 0.1);
    // Причина отказа видна интерфейсу.
    assert!(matches!(
        workspace.take_new_complaint(),
        Some(WorkspaceError::Write { .. })
    ));
}

// Проверяем, что правки копятся и уходят на диск одной записью после задержки.
#[test]
fn edits_are_written_once_after_the_delay() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-write-delay");
    // Берём путь файла настроек.
    let path = directory.file(store::FILE_NAME);
    // Собираем владельца настроек.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(WorkspaceStore::at(path.clone()), &layout);
    // Правим компоновку несколько раз в одном кадре.
    let mut output = Context::default().run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Скрываем библиотеку.
        workspace.apply(
            WorkspaceAction::TogglePanel(PanelId::Library),
            ui.ctx(),
            &layout,
        );
        // Выбираем увеличенный масштаб.
        workspace.apply(
            WorkspaceAction::SetScale(UiScale::Percent150),
            ui.ctx(),
            &layout,
        );
    });
    // Освобождаем то, что собрал кадр.
    output.textures_delta.clear();
    // Файла ещё нет: запись ждёт задержку.
    assert!(!path.exists());
    // Время ещё не пришло: записи быть не должно.
    workspace.tick(WRITE_DELAY_SECONDS / 2.0);
    // Файла по-прежнему нет.
    assert!(!path.exists());
    // Задержка истекла: настройки уходят на диск.
    workspace.tick(WRITE_DELAY_SECONDS + 0.1);
    // Файл появился.
    assert!(path.exists());
    // Читаем его обратно: правки сохранились обе.
    match WorkspaceStore::at(path).load(&layout) {
        // Ждём успешно прочитанные настройки.
        LoadOutcome::Loaded(settings) => {
            // Библиотека осталась скрытой.
            assert!(!settings.library_visible);
            // Масштаб остался увеличенным.
            assert_eq!(settings.scale, UiScale::Percent150);
        }
        // Любой другой исход означает, что запись не сработала.
        other => panic!("файл настроек обязан читаться, получено {other:?}"),
    }
}

// Проверяем, что размер, который выставили наши пределы, не считается выбором пользователя.
#[test]
fn sizes_clamped_by_limits_are_not_saved() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-clamped-size");
    // Собираем владельца настроек.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(
        WorkspaceStore::at(directory.file(store::FILE_NAME)),
        &layout,
    );
    // Считаем план для узкого окна: библиотека упирается в наш предел.
    let window = Vec2::new(800.0, 427.0);
    let plan = workspace.plan(window, &layout);
    // Отдаём владельцу размер, который получился после нашего предела.
    let ctx = Context::default();
    workspace.observe_size(PanelId::Library, plan.sizes.library, &plan, &ctx);
    // Размер панели остаётся незаданным: пользователь его не менял.
    assert_eq!(
        workspace.settings().library_width,
        None,
        "предел окна не должен затирать выбор пользователя",
    );
    // Настоящее перетаскивание кромки запоминается.
    workspace.observe_size(PanelId::Library, 300.0, &plan, &ctx);
    // Новый размер записан.
    assert_eq!(workspace.settings().library_width, Some(300.0));
}

// Проверяем, что сброс компоновки возвращает стартовые значения и забывает размеры панелей.
#[test]
fn reset_layout_keeps_how_objects_are_tracked() {
    let directory = TempDir::new("workspace-tracking");
    let path = directory.file(store::FILE_NAME);
    let text = "version = 2\n[tracking]\nnetwork = \"when-in-doubt\"\nevery_frames = 9\n";
    std::fs::write(&path, text).unwrap();
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(WorkspaceStore::at(path), &layout);
    let written = workspace.settings().tracking.clone();
    assert_eq!(written.every_frames, 9);
    assert_eq!(written.network, tracking::NetworkUse::WhenInDoubt);
    workspace.reset_layout(&Context::default(), &layout);
    assert_eq!(workspace.settings().tracking, written);
}

#[test]
fn reset_layout_returns_starting_sizes() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-reset");
    // Собираем владельца настроек.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(
        WorkspaceStore::at(directory.file(store::FILE_NAME)),
        &layout,
    );
    // Создаём контекст без окна: он помнит размеры панелей между кадрами.
    let context = Context::default();
    // Просим изменить компоновку через меню.
    let mut output = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Скрываем таймлайн.
        workspace.apply(
            WorkspaceAction::TogglePanel(PanelId::Timeline),
            ui.ctx(),
            &layout,
        );
    });
    // Освобождаем то, что собрал кадр.
    output.textures_delta.clear();
    // Таймлайн скрыт.
    assert!(!workspace.settings().panel_visible(PanelId::Timeline));
    // Возвращаем стартовую компоновку.
    let mut output = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Пункт меню «Reset layout».
        workspace.apply(WorkspaceAction::ResetLayout, ui.ctx(), &layout);
    });
    // Освобождаем то, что собрал кадр.
    output.textures_delta.clear();
    // Настройки вернулись к стартовым значениям из геометрии окна.
    assert_eq!(
        workspace.settings(),
        &WorkspaceSettings::from_layout(&layout)
    );
}

// Проверяем, что масштаб интерфейса доходит до egui и уменьшает минимальный размер окна.
#[test]
fn scale_reaches_egui_and_fixes_minimum_window() {
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-scale");
    // Собираем владельца настроек.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(
        WorkspaceStore::at(directory.file(store::FILE_NAME)),
        &layout,
    );
    // Создаём контекст без окна.
    let context = Context::default();
    // Выбираем полуторный масштаб через меню.
    let mut output = context.run_ui(input_with_window(Vec2::new(1200.0, 640.0)), |ui| {
        // Действие меню Layout.
        workspace.apply(
            WorkspaceAction::SetScale(UiScale::Percent150),
            ui.ctx(),
            &layout,
        );
        // Владелец отдаёт масштаб окну в этом же кадре.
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
    // Готовим временный каталог.
    let directory = TempDir::new("workspace-scale-once");
    // Собираем владельца настроек.
    let layout = LayoutConfig::default();
    let mut workspace = Workspace::load(
        WorkspaceStore::at(directory.file(store::FILE_NAME)),
        &layout,
    );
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
