//! Компоновка окна: панели собираются по плану владельца настроек рабочего пространства.
//!
//! Отдельный подмодуль у приложения, потому что компоновка — это не документ и не состояние
//! интерфейса: у неё свой владелец (`workspace`), свои правила (пределы, защищающие центр)
//! и своя проверка без окна. Здесь только сборка панелей по готовому плану.
//!
//! Порядок панелей прежний и менять его нельзя: он и есть композиция окна — шапка, служебная
//! полоса, место инспектора, таймлайн, библиотека, содержимое инспектора и центральное превью.

// Импортируем панели egui.
use crate::widgets::deed;
use egui::{Panel, Ui};

// Импортируем панели окна: каждая рисует свою зону.
use crate::state::voice::DrawnWords;
use crate::ui::{
    left_library, preview, scopes,
    status_bar::{self, StatusWish},
    timeline, top_bar, window_frame,
};
// Импортируем помощники рамок панелей.
use crate::widgets::chrome::{panel_frame, panel_frame_with_margin, panel_surface_frame};
// Импортируем имена панелей (они же ключи их состояния в egui) и измерение размера по оси.
use crate::workspace::{PanelId, panel_axis_size};

// Импортируем оправу панелей: отступы рамок, подложку окна и скруглённые углы.
use super::panel_chrome::{
    PanelMargins, contained, paint_surface_corners, paint_window_background, surface_rect,
};

// Импортируем владельца интерфейса: компоновка работает с его полями.
use super::EditorApp;
use super::filmstrip::TimelineVisuals;
// Импортируем счёт доступности разбора: библиотека показывает по нему кнопку ввоза файлов.
use super::import_availability;
use super::inspector_panel;

// Рисуем полный кадр интерфейса из панелей: окно и headless-тест идут одним путём.
pub fn show_panels(app: &mut EditorApp, ui: &mut Ui) {
    // Размер окна в точках: от него зависят размеры панелей и место центра.
    let window = ui.max_rect().size();
    // Считаем план компоновки для текущего размера окна.
    let plan = app.workspace.plan(window, &app.config.layout);
    // Авто-панели должны следовать за планом: egui помнит их прошлый размер и иначе не менял бы его.
    app.workspace.sync_auto_panels(&plan, ui.ctx());
    // Отступы рамок выводятся из токенов оправы: зазоры принадлежат панелям, а не этому файлу.
    let margins = PanelMargins::from_chrome(&app.config.layout.panel_chrome);
    // Подложка окна заливается первой: отступы и зазоры панелей прозрачны для их рамок.
    paint_window_background(ui, app.config.theme.window_bg);
    // Поверхности панелей, чьи углы нужно скруглить после отрисовки содержимого.
    let mut rounded_surfaces: Vec<egui::Rect> = Vec::with_capacity(4);
    // Заранее берём размеры, пределы и видимость панелей: их задаёт владелец настроек.
    let library_slot = app.workspace.slot(PanelId::Library, &plan);
    let inspector_slot = app.workspace.slot(PanelId::Inspector, &plan);
    let timeline_slot = app.workspace.slot(PanelId::Timeline, &plan);
    // Читаем настройки проекта: размер кадра и частоту кадров вместо прежних констант.
    let settings = app.controller.document().settings();
    // Длительность последовательности считается по содержимому всех дорожек документа.
    let duration = app.controller.document().content_duration();
    // Шапка идёт первой: она занимает верхнюю полосу окна.
    let top_actions = Panel::top("top_bar")
        // Высота шапки задана в геометрии окна.
        .exact_size(app.config.layout.top_bar_height)
        // Фон панели без дополнительных отступов.
        .frame(panel_frame_with_margin(
            app.config.theme.window_bg,
            egui::Margin::ZERO,
        ))
        .show_separator_line(false)
        .show(ui, |ui| {
            // Меню не спрашивает диск: пропавшие проекты наблюдатель уже отсеял.
            let recent = app.workspace.recent_offered();
            // Шапка получает состояние файла проекта: подпись и содержимое меню File.
            let file = top_bar::FileStatus {
                // Состояние сохранности считает владелец документа, а не шапка.
                save: app.controller.save_state(),
                // Почему в файл не записать, знает хозяин файла.
                trouble: app.controller.home().trouble(),
                is_homeless: app.controller.home().is_homeless(app.controller.host()),
                // Путь файла проекта знает поток работы с файлом.
                location: app.save.location(),
                // Время последней записи приходит от успешной записи, а не от часов кадра.
                saved_at: app.controller.saved_at(),
                // Включено ли автоматическое сохранение.
                autosave: app.save.autosave_enabled(),
                recent: &recent,
                variants: app.controller.variants(),
            };
            // Шапка возвращает действия: меню файла, меню компоновки и кнопки окна.
            deed::in_panel(ui, ("top_bar", None), |ui| {
                top_bar::show(
                    ui,
                    &mut app.state,
                    &app.config,
                    app.workspace.settings(),
                    app.workspace.memory(),
                    file,
                )
            })
        })
        // Забираем действия, которые собрала шапка.
        .inner;
    // Действия шапки исполняет приложение: оно знает и документ, и настройки компоновки.
    app.apply_top_bar_actions(top_actions, ui.ctx());
    // Служебную полосу регистрируем раньше таймлайна, чтобы она легла ниже него.
    let strip = Panel::bottom("status_bar")
        // Высота служебной полосы задана в геометрии окна.
        .exact_size(app.config.layout.status_bar_height)
        // Фон служебной полосы темнее панелей.
        .frame(panel_frame(app.config.theme.window_bg))
        .show_separator_line(false)
        .show(ui, |ui| {
            // Статус читает документ: у панели нет права менять его.
            let document = app.controller.document();
            let waits_for = app.show_waits_for(ui.ctx());
            let wish = deed::in_panel(ui, ("status_bar", None), |ui| {
                status_bar::show(ui, &app.state, &app.config, document, waits_for)
            });
            match wish {
                Some(StatusWish::ProjectSettings) => app.open_project_settings(),
                Some(StatusWish::Diagnostics) => app.open_diagnostics(),
                Some(StatusWish::Note(wish)) => app.follow_note_wish(wish, ui.ctx()),
                Some(StatusWish::StopWork(number)) => app.stop_awaited(number),
                Some(StatusWish::Exports) => app.open_export(),
                Some(StatusWish::Offer) => app.take_notice_offer(),
                None => {}
            }
        })
        .response;
    // Закрыло ли полосу что-нибудь, видно, только когда собран весь кадр.
    app.state.drawn_notice = Some(DrawnWords {
        layer: strip.layer_id,
        plate: strip.rect,
        is_whole: true,
    });
    // Инспектор занимает место раньше таймлайна, поэтому стоит во всю высоту окна.
    let inspector_place = inspector_panel::reserve(app, ui, inspector_slot, &margins);
    let memory = app.workspace.memory();
    let timeline_margin = margins.timeline_beside(|panel| memory.panel_visible(panel));
    // Таймлайн тянется за верхнюю кромку: размер задаёт пользователь, пределы — план компоновки.
    // Скрытая панель просто не рисуется: место немедленно достаётся центру,
    // а её размер egui помнит и вернёт, когда панель снова покажут.
    let timeline_actions = if timeline_slot.visible {
        // Панель показана: рисуем её и забираем действия.
        Panel::bottom(PanelId::Timeline.panel_id())
            // Пределы не дают таймлайну съесть центр.
            .size_range(timeline_slot.range)
            // Стартовый размер берётся из настроек рабочего пространства.
            .default_size(timeline_slot.size)
            // Кромку можно тянуть мышью.
            .resizable(true)
            // Рамка поверхности: зазор сверху и отступы окна по бокам принадлежат таймлайну.
            .frame(panel_surface_frame(
                app.config.theme.timeline_bg,
                timeline_margin,
            ))
            // Разделитель резервирует лишнюю полоску в отступе: зазор у нас уже задан токенами.
            .show_separator_line(false)
            .show(ui, |ui| {
                if deed::in_panel(ui, ("table", None), |ui| app.show_open_table(ui)) {
                    ui.take_available_space();
                    return Vec::new();
                }
                // Доступность кнопок истории считает владелец документа, а не панель.
                let history = app.history_buttons();
                // Панель обязана знать, живёт ли ещё её транзакция жеста.
                let document_gesture = app.gesture_status();
                // Панель показывает и меняет настройки рабочего пространства своего уровня.
                let options = timeline::TimelineOptions {
                    // Пауза при скраббинге живёт в настройках рабочего пространства.
                    pause_on_scrub: app.workspace.settings().pause_on_scrub,
                    mixer_visible: app.workspace.memory().mixer_visible,
                    occupied: app.workspace.settings().occupied,
                };
                // Таймлайн получает документ только на чтение и возвращает намерения.
                let visuals = TimelineVisuals {
                    filmstrips: &app.filmstrips,
                    library: &app.library_media,
                    missing: app.save.unresolved_sources(),
                    automation: app.sound.automation(),
                };
                let inputs = timeline::TimelineInputs {
                    history,
                    document_gesture,
                    before_drag: app.controller.document_before_preview(),
                    trail: app.controller.view().trail(),
                    options,
                    visuals: &visuals,
                };
                let known = app.controller.known();
                let actions = deed::in_panel(ui, ("timeline", None), |ui| {
                    timeline::show(ui, &mut app.state, &app.config, &known, inputs)
                });
                // Панель забирает отведённое ей место: иначе egui измерил бы её по содержимому,
                // и таймлайн оказался бы короче, а остаток места ушёл бы центру.
                ui.take_available_space();
                // Отдаём действия панели наружу.
                actions
            })
            // Действия панели.
            .inner
    } else {
        // Панель скрыта: действий нет.
        Vec::new()
    };
    // Применяем намерения таймлайна до отрисовки инспектора: он увидит свежий документ.
    app.apply_timeline_actions(timeline_actions, ui.ctx());
    // Библиотека тянется за правую кромку и тоже может быть скрыта.
    let scopes = app.workspace.memory().scopes;
    let mut library_frame = if scopes.open {
        // Приборы стоят на месте библиотеки и той же ширины.
        let changed = Panel::left(PanelId::Library.panel_id())
            .size_range(library_slot.range)
            .default_size(library_slot.size)
            .resizable(true)
            .frame(panel_surface_frame(
                app.config.theme.panel_bg,
                margins.library,
            ))
            .show_separator_line(false)
            .show(ui, |ui| {
                contained(ui, "scopes", |ui| {
                    deed::in_panel(ui, ("scopes", None), |ui| {
                        scopes::show(ui, scopes, &mut app.state.scopes, &app.config)
                    })
                })
            })
            .inner;
        if let Some(settings) = changed {
            app.set_scopes(settings, ui.ctx());
        }
        left_library::LibraryFrame::default()
    } else if library_slot.visible {
        // Разбираем приложение на независимые владельцы: панель читает документ и очередь,
        // а состояние интерфейса правится ею же. Разбор полей нужен потому, что панель
        // берёт документ у контроллера и состояние одновременно — целым `&mut app` это не выразить.
        let EditorApp {
            ref mut state,
            ref controller,
            ref imports,
            ref save,
            ref engine_ports,
            ref library_media,
            ref config,
            ..
        } = *app;
        // Данные библиотеки: очередь импорта, недоступные файлы и возможность разбора.
        let inputs = left_library::LibraryInputs {
            // Очередь незавершённых импортов.
            imports,
            // Источники открытого проекта, файлы которых недоступны.
            unresolved: save.unresolved_sources(),
            // Ввозит файлы служба: есть ли ей кем работать, знает она сама.
            analysis: import_availability(engine_ports),
            // Готовые library thumbnail и waveform для read-only отрисовки карточек.
            media: library_media,
        };
        // Панель показана: рисуем библиотеку.
        Panel::left(PanelId::Library.panel_id())
            // Пределы не дают библиотеке съесть центр.
            .size_range(library_slot.range)
            // Стартовый размер берётся из настроек рабочего пространства.
            .default_size(library_slot.size)
            // Кромку можно тянуть мышью.
            .resizable(true)
            // Рамка поверхности: отступ окна слева и зазор до превью справа принадлежат библиотеке.
            .frame(panel_surface_frame(config.theme.panel_bg, margins.library))
            // Разделитель резервирует лишнюю полоску в отступе: зазор у нас уже задан токенами.
            .show_separator_line(false)
            .show(ui, |ui| {
                // Панель читает документ и возвращает намерения и видимую часть: менять документ она не может.
                contained(ui, "library", |ui| {
                    let tab = state.library.tab.label();
                    deed::in_panel(ui, ("library", Some(tab)), |ui| {
                        left_library::show(ui, state, config, controller.document(), inputs)
                    })
                })
            })
            // Итог панели.
            .inner
    } else {
        // Панель скрыта: ни намерений, ни видимых карточек нет.
        left_library::LibraryFrame::default()
    };
    // Видимая часть библиотеки уходит владельцу медиакэша: приложение подаст по ней запросы
    // сразу после этого кадра панелей, не дожидаясь следующего.
    app.visible_library_media = core::mem::take(&mut library_frame.visible);
    // Применяем намерения библиотеки: импорт, удаление источника и работа с очередью.
    app.apply_library_actions(library_frame.actions);
    // Выделенные буквы относятся к одному титру: с новым выделением о них забывают.
    let selected = app.state.selection().clips().to_vec();
    app.state.title_tool.keep_only(&selected);
    if app.state.title_tool.take_finished() {
        app.controller.finish_typing();
    }
    inspector_panel::show(app, ui, inspector_place);
    // Центральная зона рисуется последней: она занимает всё, что осталось от панелей.
    let scopes = app.workspace.memory().scopes;
    let center_margin = margins.center(|panel| app.workspace.memory().panel_visible(panel));
    let central = egui::CentralPanel::default()
        // Фон вокруг кадра preview.
        .frame(panel_surface_frame(
            app.config.theme.panel_bg,
            center_margin,
        ))
        // Панель возвращает намерения после отрисовки, чтобы не менять app во время borrow текстуры.
        .show(ui, |ui| {
            // Разбираем независимых владельцев, чтобы texture могла жить рядом с изменяемым canvas-state.
            let EditorApp {
                state,
                controller,
                frames,
                config,
                ..
            } = app;
            // Поверхность берёт только представленную текстуру и её настоящее время.
            let presented = frames.current();
            let surface = preview::PreviewSurface {
                texture: presented.map(|frame| frame.texture()),
                shown_at: presented.map(|frame| frame.at()),
                status: state.player.preview_status(),
                scopes,
                quality: controller.view().preview_quality(),
            };
            // Выделение остаётся входом inspector и overlays, но не изображения preview.
            let known = controller.known();
            deed::in_panel(ui, ("viewer", None), |ui| {
                preview::show(ui, state, config, settings, &known, duration, surface)
            })
        })
        // Поверхность превью нужна для скругления углов, поэтому берём и ответ панели целиком.
        ;
    rounded_surfaces.push(surface_rect(central.response.rect, center_margin));
    // Действия транспорта и меню принадлежат приложению, а не layout.
    let preview_actions = central.inner;
    // Применяем действия после завершения borrow поверхности и UI-кадра.
    app.apply_preview_actions(preview_actions, ui.ctx());
    // Размеры панелей egui помнит сам: читаем их и запоминаем только настоящие правки пользователя.
    for panel in PanelId::ALL {
        // Скрытая панель размера не занимает: запоминать нечего.
        if !app.workspace.memory().panel_visible(panel) {
            // Переходим к следующей панели.
            continue;
        }
        // Размер панели из памяти egui: он уже приведён к пределам плана.
        if let Some(state) = egui::PanelState::load(ui.ctx(), panel.panel_id()) {
            // Отдаём владельцу настроек измеренный размер панели по её оси.
            app.workspace
                .observe_size(panel, panel_axis_size(&state, panel), &plan);
            // Поверхность панели — её внешний прямоугольник без отступов рамки.
            let margin = match panel {
                // Отступы библиотеки.
                PanelId::Library => margins.library,
                // Отступы инспектора.
                PanelId::Inspector => margins.inspector,
                // Отступы таймлайна.
                PanelId::Timeline => timeline_margin,
            };
            // Запоминаем поверхность для скругления углов.
            rounded_surfaces.push(surface_rect(state.outer_rect, margin));
        }
    }
    // Скругляем углы поверхностей после отрисовки содержимого: оно о скруглении не знает.
    paint_surface_corners(
        ui,
        &app.config.layout.panel_chrome,
        app.config.theme.window_bg,
        app.config.theme.panel_edge,
        rounded_surfaces,
    );
    // Полосы захвата кромок окна рисуются последними: они должны получать ввод раньше панелей.
    window_frame::resize_edges(ui);
}
