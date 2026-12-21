//! Маркеры линейки на настоящем кадре: постановка, выбор, перетаскивание и удаление.
//!
//! Маркер принадлежит документу, поэтому каждый сценарий проверяется по документу и по истории
//! правок: постановка даёт одну запись, перетаскивание — одну, отмена возвращает прежнее время.
//! Ввод приходит настоящими событиями egui, а полоса линейки и плашка клипа ищутся по фигурам
//! кадра, поэтому тест не знает про внутреннее устройство панели.

// Импортируем приложение под тестом.
use super::EditorApp;
use crate::widgets::timeline_icons::TimelineIconKind;
// Импортируем помощники кадров: тесты идут тем же путём, что окно.
use super::tests::{
    clip_chip_rects, collect_vertical_lines, pointer_events, raw_input, ruler_band, run_frame,
    run_frame_output, run_headless_click, settle_frame, toolbar_button_center,
};
// Импортируем общий помощник перетаскивания: жест идёт настоящими событиями egui.
use super::gesture_tests::{drag_from_to, secs};
// Импортируем конфиг приложения: цвета плашек берутся из него.
use crate::config::AppConfig;
// Импортируем маркер проекта: тест читает его по документу.
use crate::model::marker::Marker;
// Импортируем точное время: время маркера сравнивается точно.
use crate::model::time::Time;
use egui::{Context, Event, Key, Modifiers, Pos2};

// Открываем приложение с эталонным набором и ставим маркер кнопкой тулбара.
//
// Возвращаем приложение, контекст кадров и плашку клипа: по ней считается шкала времени панели,
// потому что клип эталонного набора начинается в нуле проекта.
fn app_with_marker() -> (EditorApp, Context, egui::Rect) {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели: по нему клик попадает в кнопку тулбара.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Маркер ставится кнопкой тулбара: плейхед стоит в начале проекта.
    let add_button = toolbar_button_center(&context, TimelineIconKind::Marker);
    run_headless_click(&context, &mut app, add_button);
    // Кадр после команды: панель обновляется и запоминает новое состояние.
    settle_frame(&context, &mut app, 0.1);
    // Плашка видеоклипа: клип начинается в нуле проекта.
    let chip = clip_chip_rects(
        &run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.15)).shapes,
        app.config.theme.clip_video,
    )
    .into_iter()
    .next()
    .expect("кадр нарисовал плашку клипа");
    // Возвращаем приложение, контекст и плашку.
    (app, context, chip)
}

// Проверяем, что постановка маркера выбирает его и что перетаскивание даёт одну запись истории.
#[test]
fn marker_is_selected_on_creation_and_moves_with_one_undo() {
    // Приложение с уже поставленным маркером.
    let (mut app, context, chip) = app_with_marker();
    // Маркер появился в документе и сразу выбран: кнопка удаления готова к работе.
    let marker = app
        .document()
        .markers()
        .first()
        .map(Marker::id)
        .expect("маркер поставлен");
    assert_eq!(app.state.marker.selected(), Some(marker));
    // Полоса линейки и плашка клипа: по ним считается место маркера и шкала времени.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.2)).shapes;
    // Полоса линейки отдаёт свои границы и середину по вертикали.
    let ruler = ruler_band(&shapes, &app.config).expect("кадр нарисовал линейку");
    // Середина полосы линейки по вертикали: там живут маркеры.
    let ruler_y = ruler.2;
    // Тянем маркер из нуля на четверть длины клипа.
    let from = Pos2::new(chip.min.x, ruler_y);
    let to = Pos2::new(chip.min.x + chip.width() / 4.0, ruler_y);
    drag_from_to(&context, &mut app, from, to);
    // Маркер уехал вперёд: жест документа дошёл до владельца.
    let moved = app.document().markers()[0].at();
    assert!(moved > Time::ZERO, "маркер не сдвинулся: {moved:?}");
    // Перетаскивание дало ровно одну запись истории.
    assert!(app.controller.can_undo(), "перетаскивание не записалось");
    app.controller.undo().expect("отмена проходит");
    // Отмена вернула маркер в начало проекта, а сам маркер остался: отменился жест, не постановка.
    assert_eq!(app.document().markers()[0].at(), Time::ZERO);
    assert_eq!(
        app.document().markers().len(),
        1,
        "отмена убрала сам маркер"
    );
    // Вторая отмена снимает саму постановку: перетаскивание записалось одной записью.
    app.controller.undo().expect("отмена постановки проходит");
    assert!(
        app.document().markers().is_empty(),
        "постановка не отменилась"
    );
    assert!(
        !app.controller.can_undo(),
        "перетаскивание записалось несколькими записями истории"
    );
}

// Проверяем кнопку удаления маркера: она стирает выбранный маркер и отменяется одной записью.
#[test]
fn delete_removes_the_selected_marker_when_no_clip_is_selected() {
    // Приложение с уже поставленным маркером.
    let (mut app, context, _chip) = app_with_marker();
    // Маркер есть в документе.
    assert_eq!(app.document().markers().len(), 1);
    // Клипы не выделены: удаление относится к маркеру.
    app.state.clear_selection();
    let delete_button = toolbar_button_center(&context, TimelineIconKind::Delete);
    run_headless_click(&context, &mut app, delete_button);
    // Маркер исчез из документа: команда дошла до владельца.
    assert!(
        app.document().markers().is_empty(),
        "маркер остался на линейке"
    );
    // Выделение маркера снято: интерфейс не держит исчезнувший объект.
    assert_eq!(app.state.marker.selected(), None);
    // Отмена возвращает маркер.
    app.controller.undo().expect("отмена удаления проходит");
    assert_eq!(app.document().markers().len(), 1);
}

// Проверяем правку имени маркера: двойной клик открывает поле, Enter сохраняет имя в документе.
//
// Это же проверяет, что двойной клик не закрывает поле сам: ветки открытия и закрытия
// не могут сработать в одном кадре.
#[test]
fn double_click_opens_the_name_field_and_enter_saves_the_name() {
    // Приложение с уже поставленным маркером: плашка клипа этому тесту не нужна.
    let (mut app, context, _chip) = app_with_marker();
    // Маркер выбран постановкой.
    let marker = app
        .document()
        .markers()
        .first()
        .map(Marker::id)
        .expect("маркер поставлен");
    // Кадр с маркером: его линия ищется по цвету, а не по догадке о геометрии.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.25)).shapes;
    // Вертикаль берётся у полосы линейки: там живут маркеры.
    let ruler_y = ruler_band(&shapes, &app.config)
        .expect("кадр нарисовал линейку")
        .2;
    // Линия выбранного маркера рисуется акцентным цветом окна.
    let mut lines = Vec::new();
    // Обходим фигуры кадра и собираем подходящие отрезки.
    for clipped in &shapes {
        collect_vertical_lines(&clipped.shape, app.config.theme.accent, &mut lines);
    }
    // Маркер на линейке один: его координата и есть точка двойного клика.
    let marker_x = lines
        .first()
        .map(|line| line.0)
        .expect("кадр нарисовал линию выбранного маркера");
    // Точка двойного клика по линии маркера.
    let at = Pos2::new(marker_x, ruler_y);
    // Двойной клик: две пары нажатия и отпускания подряд. Промежуток между кликами короткий
    // (это и делает клик двойным), но от предыдущего клика по кнопке тулбара пара отстоит
    // заметно: иначе egui счёл бы второй клик третьим подряд и двойного клика не было бы.
    run_frame(&context, &mut app, pointer_events(at, true), 2.0);
    run_frame(&context, &mut app, pointer_events(at, false), 2.05);
    run_frame(&context, &mut app, pointer_events(at, true), 2.2);
    run_frame(&context, &mut app, pointer_events(at, false), 2.25);
    // Поле имени живёт в области поверх панели: ей нужен кадр на измерение.
    settle_frame(&context, &mut app, 2.3);
    // Двойной клик открыл поле: правка имени началась и не закрылась тем же кадром.
    assert_eq!(
        app.state.marker.editor(),
        Some(marker),
        "двойной клик не открыл поле имени маркера"
    );
    // Набираем имя: поле ввода запрашивает фокус при открытии.
    run_frame(
        &context,
        &mut app,
        vec![Event::Text("Chorus".to_string())],
        2.4,
    );
    // Enter подтверждает ввод.
    run_frame(
        &context,
        &mut app,
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        2.5,
    );
    // Имя сохранено командой документа: подпись принадлежит проекту, а не интерфейсу.
    assert_eq!(
        app.document().markers()[0].name(),
        Some("Chorus"),
        "имя маркера не сохранилось в документе"
    );
    // Поле закрылось после подтверждения.
    assert_eq!(app.state.marker.editor(), None);
    // Отмена возвращает прежнее состояние: имя было изменено одной записью истории.
    app.controller
        .undo()
        .expect("отмена переименования проходит");
    assert_eq!(app.document().markers()[0].name(), None);
}

// Проверяем приёмку прилипания маркера: он не липнет к своему прежнему месту.
//
// Маркер стоит далеко от плейхеда и границ клипов: единственная цель, которая могла бы его
// удержать, — он сам. Плейхед уведён в начало нарочно, иначе он притянул бы маркер по делу.
//
// Маркер стоял целью прилипания и для самого себя: маленькое движение возвращало его ровно
// туда, где он был, и жест «залипал». Здесь маркер сдвигают внутри порога прилипания, и он
// обязан сдвинуться — притягивать его должно содержимое таймлайна, а не собственный хвост.
#[test]
fn marker_drag_does_not_snap_back_to_its_own_place() {
    // Приложение эталонного набора: кадр раскладывает панели.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр нужен, чтобы клик попал в кнопку тулбара.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Маркер ставится не в начале проекта: там же стоит плейхед, а он — законная цель прилипания.
    app.apply_transport_action(crate::state::player::TransportAction::Seek(secs(4.0)));
    // Ставим маркер кнопкой тулбара: он окажется на четвёртой секунде.
    let add_button = toolbar_button_center(&context, TimelineIconKind::Marker);
    run_headless_click(&context, &mut app, add_button);
    // Уводим плейхед в начало: рядом с маркером не остаётся ни одной цели прилипания.
    app.apply_transport_action(crate::state::player::TransportAction::GoToStart);
    // Кадр после команды: панель обновляется и запоминает состояние.
    settle_frame(&context, &mut app, 0.1);
    // Маркер выбран постановкой: его время запоминаем до жеста.
    let before = app.document().markers()[0].at();
    assert!(before > Time::ZERO, "маркер поставлен не туда: {before:?}");
    // Кадр с маркером: его линия ищется по цвету выбранного маркера.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.2)).shapes;
    // Вертикаль берётся у полосы линейки.
    let ruler_y = ruler_band(&shapes, &app.config)
        .expect("кадр нарисовал линейку")
        .2;
    // Линия выбранного маркера рисуется акцентным цветом окна.
    let mut lines = Vec::new();
    for clipped in &shapes {
        collect_vertical_lines(&clipped.shape, app.config.theme.accent, &mut lines);
    }
    // Координата маркера на линейке.
    let marker_x = lines
        .first()
        .map(|line| line.0)
        .expect("кадр нарисовал линию выбранного маркера");
    // Нажатие на линии маркера открывает жест.
    let start = Pos2::new(marker_x, ruler_y);
    run_frame(&context, &mut app, pointer_events(start, true), 1.0);
    // Двигаем курсор на семь точек: этого хватает, чтобы egui увидел перетаскивание
    // (порог отличия клика от жеста меньше), но всё ещё меньше порога прилипания в восемь точек.
    let near = Pos2::new(marker_x + 7.0, ruler_y);
    run_frame(
        &context,
        &mut app,
        vec![egui::Event::PointerMoved(near)],
        1.05,
    );
    // Отпускание подтверждает жест.
    run_frame(&context, &mut app, pointer_events(near, false), 1.1);
    // Маркер сдвинулся: своё прежнее место его больше не притягивает.
    let after = app.document().markers()[0].at();
    assert_ne!(
        after, before,
        "маркер вернулся на прежнее место: он притянулся к самому себе"
    );
    assert!(after > before, "маркер уехал не в ту сторону: {after:?}");
}
