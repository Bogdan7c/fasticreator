//! Тесты кадра интерфейса: рисуем настоящий кадр без окна и без GPU.
//! Тесты идут тем же путём, что настоящее окно: `EditorApp::compose` в `egui::Context::run_ui`.

// Импортируем всё из родительского модуля приложения.
use super::*;
// Импортируем команду монтажа: тесты жеста отправляют её тем же путём, что и панель.
use crate::editor::EditorCommand;
// Импортируем наборы данных для проверки выбора сценария.
use crate::model::fixtures::{Fixture, FixtureId};
// Импортируем точное время: по тикам проверяется шаг именно 30000/1001.
use crate::model::time::Time;
// Импортируем единое действие транспорта: app применяет его как настоящая preview-панель.
use super::editor_actions::EditorActionRequest;
use crate::state::EditorInputZone;
use crate::state::player::TransportAction;
// Импортируем egui-типы, нужные headless-кадру и проверке клика.
use eframe::egui::{
    Context, Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect, Shape,
    TouchPhase, Vec2,
};

// Размер headless-окна совпадает со стартовым размером окна в main.rs.
pub(super) const HEADLESS_WINDOW: Vec2 = Vec2::new(1360.0, 780.0);

// Внешние размеры панелей в headless-окне, пока пользователь кромки не двигал.
//
// Тесты ищут элементы «внутри инспектора» или «под таймлайном» по координатам; эти границы
// берутся из того же плана, по которому компонуется окно, а не из чисел, которые могли устареть.
pub(super) fn headless_panel_sizes(
    config: &crate::config::AppConfig,
) -> crate::workspace::limits::PanelSizes {
    // Авто-режим без скрытых панелей: именно так стартует чистое окно.
    crate::workspace::PanelPlan::for_window(
        HEADLESS_WINDOW,
        &config.layout,
        crate::workspace::limits::PanelRequests::default(),
        crate::workspace::PanelVisibility::default(),
    )
    .sizes
}

// Подписи по одной на каждую из шести зон: они доказывают охват полного кадра.
const PANEL_MARKERS: [&str; 6] = [
    // Верхняя шапка: имя проекта по умолчанию.
    "Untitled",
    // Левая библиотека: кнопка ввоза файлов.
    "Import",
    // Центральный плеер: заголовок панели.
    "Player",
    // Правая панель свойств: состояние без выделения клипа.
    "Select a clip to edit its properties.",
    // Нижний таймлайн: имя видеодорожки эталонного набора.
    "Cover",
    // Служебная полоса статуса: версия макета.
    "Fasticut 0.1",
];

// Номера кнопок тулбара таймлайна в порядке отрисовки: панель рисует их слева направо.
pub(super) const DELETE_BUTTON_INDEX: usize = 6;
// Кнопка маркера идёт сразу за удалением.
pub(super) const MARKER_BUTTON_INDEX: usize = 7;
// Кнопка удаления выбранного маркера идёт сразу за кнопкой постановки маркера.
pub(super) const DELETE_MARKER_BUTTON_INDEX: usize = 8;
// Кнопка отмены стоит второй в тулбаре: сразу после курсора.
const UNDO_BUTTON_INDEX: usize = 1;
// Кнопка повтора идёт сразу за отменой.
const REDO_BUTTON_INDEX: usize = 2;

// Прогоняем кадр интерфейса без окна и возвращаем подписи, которые кадр нарисовал.
fn run_headless_frame(app: &mut EditorApp) -> Vec<String> {
    // Создаём контекст egui без окна, без GPU и без драйверов.
    let context = Context::default();
    // Гоняем один кадр без ввода: мышь и клавиатура не участвуют.
    run_frame(&context, app, Vec::new(), 0.0)
}

// Прогоняем один кадр в готовом контексте: ввод и время приходят от теста.
// Контекст переиспользуется там, где важно состояние взаимодействия (нажатие мыши).
pub(super) fn run_frame(
    context: &Context,
    app: &mut EditorApp,
    events: Vec<Event>,
    time: f64,
) -> Vec<String> {
    // Рисуем кадр и получаем его фигуры.
    let output = run_frame_output(context, app, raw_input(events, time));
    // Собираем подписи всех фигур кадра для проверок охвата панелей.
    let mut texts = Vec::new();
    // Панели вкладывают свои фигуры в общий список кадра.
    for clipped in &output.shapes {
        // Обходим каждую фигуру кадра.
        collect_text(&clipped.shape, &mut texts);
    }
    // Возвращаем собранные подписи.
    texts
}

// Прогоняем один кадр и отдаём его вывод целиком: фигуры нужны проверкам геометрии контролов.
pub(super) fn run_frame_output(
    context: &Context,
    app: &mut EditorApp,
    input: RawInput,
) -> eframe::egui::FullOutput {
    // Рисуем полный кадр тем же путём, что и настоящее окно приложения.
    let mut output = context.run_ui(input, |ui| app.compose(ui));
    // Текстуры шрифтов в тесте не загружаются: подтверждаем их, как требует egui.
    output.textures_delta.clear();
    // Отдаём кадр вызывающему коду.
    output
}

// Собираем ввод кадра: экран как у окна, время от теста, фокус у окна.
pub(super) fn raw_input(events: Vec<Event>, time: f64) -> RawInput {
    RawInput {
        // Экран начинается в нуле и совпадает по размеру со стартовым окном.
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, HEADLESS_WINDOW)),
        // Время кадра нужно egui для разбора клика и жестов.
        time: Some(time),
        // События ввода приходят от теста.
        events,
        // Фокус окна есть: потеря фокуса проверяется отдельным кадром.
        focused: true,
        // Остальной ввод пуст.
        ..RawInput::default()
    }
}

// Прогоняем пустой кадр: egui сопоставляет нажатие по разметке прошлого кадра.
// После смены доступности кнопки кадру нужно устояться, иначе нажатие уйдёт в прежнее состояние.
pub(super) fn settle_frame(context: &Context, app: &mut EditorApp, time: f64) {
    // Пустой кадр без ввода: панели перерисовываются с новыми признаками контролов.
    let _ = run_frame(context, app, Vec::new(), time);
}

// Нажимаем и отпускаем левую кнопку мыши в точке: так проверяется настоящий клик.
// Кадры идут в одном контексте, иначе egui потеряет состояние нажатия.
pub(super) fn run_headless_click(context: &Context, app: &mut EditorApp, at: Pos2) {
    // Кадр с нажатием: egui запоминает, какая кнопка под курсором.
    run_frame(context, app, pointer_events(at, true), 0.0);
    // Кадр с отпусканием: клик доходит до панели и превращается в команду.
    run_frame(context, app, pointer_events(at, false), 0.05);
}

// Собираем события мыши: перевести курсор в точку и нажать или отпустить кнопку.
pub(super) fn pointer_events(at: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        // Курсор встаёт в точку клика.
        Event::PointerMoved(at),
        // Левая кнопка мыши нажимается или отпускается в той же точке.
        Event::PointerButton {
            // Точка нажатия и отпускания совпадает: клик остаётся кликом, а не перетаскиванием.
            pos: at,
            // Работаем основной кнопкой мыши.
            button: PointerButton::Primary,
            // Нажатие или отпускание.
            pressed,
            // Модификаторы не участвуют.
            modifiers: Modifiers::default(),
        },
    ]
}

// Собираем событие нажатия клавиши: так проверяется Escape во время жеста.
pub(super) fn key_press(key: Key) -> Vec<Event> {
    vec![
        // Клавиша нажата без модификаторов: Escape в жесте не требует Shift или Ctrl.
        Event::Key {
            // Логическая клавиша события.
            key,
            // Физическую клавишу тест не задаёт: она нужна играм, а не редактору.
            physical_key: None,
            // Клавиша нажимается, а не отпускается.
            pressed: true,
            // Повтор клавиши не проверяем.
            repeat: false,
            // Модификаторы не участвуют.
            modifiers: Modifiers::default(),
        },
    ]
}

// Считаем центр кнопки тулбара таймлайна по её номеру.
// Размеры кнопок заданы в панели таймлайна; если они изменятся, эта проверка изменится вместе с ними.
pub(super) fn toolbar_button_center(config: &AppConfig, index: usize) -> Pos2 {
    // Отступ строки тулбара от левого края панели.
    const ROW_PADDING: f32 = 6.0;
    // Размер квадратной кнопки тулбара.
    const BUTTON_SIZE: f32 = 26.0;
    // Зазор между кнопками строки.
    const BUTTON_SPACING: f32 = 2.0;
    // Верх панели таймлайна: окно минус служебная полоса и сама панель.
    let panel_top = HEADLESS_WINDOW.y
        - config.layout.status_bar_height
        - headless_panel_sizes(&config).timeline;
    // Середина строки тулбара по вертикали: кнопки выровнены по центру строки.
    let y = panel_top + config.layout.timeline_toolbar_height / 2.0;
    // Центр кнопки по горизонтали: тулбар рисует кнопки слева направо.
    let x = ROW_PADDING + index as f32 * (BUTTON_SIZE + BUTTON_SPACING) + BUTTON_SIZE / 2.0;
    // Возвращаем точку клика по кнопке.
    Pos2::new(x, y)
}

// Ищем рисованную подпись по её тексту и отдаём точку её центра.
// Так тесты нажимают на контролы шапки и меню, не угадывая координаты.
pub(super) fn text_center(
    // Фигуры кадра.
    shapes: &[eframe::egui::epaint::ClippedShape],
    // Текст подписи.
    label: &str,
) -> Option<Pos2> {
    // Первая найденная подпись и есть искомая.
    text_centers(shapes, label).into_iter().next()
}

// Ищем все подписи кадра с нужным текстом.
//
// Нужно там, где одна и та же подпись встречается в нескольких панелях: например слово
// «Import» есть и у подраздела библиотеки, и у кнопки ввоза файлов. Тогда тест выбирает
// нужную по положению, а не по порядку обхода фигур.
pub(super) fn text_centers(
    // Фигуры кадра.
    shapes: &[eframe::egui::epaint::ClippedShape],
    // Текст подписи.
    label: &str,
) -> Vec<Pos2> {
    // Собираем точки всех подписей кадра.
    let mut centers = Vec::new();
    // Обходим фигуры верхнего уровня.
    for clipped in shapes {
        // Вложенные списки фигур разбираются рекурсивно.
        collect_text_centers(&clipped.shape, label, &mut centers);
    }
    // Отдаём все найденные подписи в порядке отрисовки.
    centers
}

// Рекурсивно собираем точки подписей с нужным текстом.
fn collect_text_centers(
    // Фигура кадра.
    shape: &Shape,
    // Текст подписи.
    label: &str,
    // Найденные точки.
    out: &mut Vec<Pos2>,
) {
    // Разбираем фигуру по видам, которые могут нести текст.
    match shape {
        // Подпись узнаётся по содержимому нарисованного текста.
        Shape::Text(text) if text.galley.text() == label => {
            // Точка подписи сдвигается на половину её размера: получается центр.
            out.push(text.pos + text.galley.size() / 2.0);
        }
        // Списки фигур разбираются рекурсивно: панели вкладывают свои фигуры.
        Shape::Vec(shapes) => {
            // Обходим вложенные фигуры в порядке отрисовки.
            for nested in shapes {
                // Каждая вложенная фигура может нести подпись.
                collect_text_centers(nested, label, out);
            }
        }
        // Остальные фигуры текст не несут.
        _ => {}
    }
}

// Ищем ручку слайдера инспектора по нарисованным фигурам кадра.
// Ручка — круг радиуса 6 цвета `slider_knob`; в правой панели их рисуют слайдеры свойств.
fn inspector_slider_knob(
    shapes: &[eframe::egui::epaint::ClippedShape],
    config: &AppConfig,
) -> Pos2 {
    // Собираем центры всех ручек кадра.
    let mut knobs = Vec::new();
    // Обходим фигуры верхнего уровня.
    for clipped in shapes {
        // Вложенные списки фигур разбираются рекурсивно.
        collect_knobs(&clipped.shape, config, &mut knobs);
    }
    // Правая панель свойств занимает полосу у правого края окна.
    let inspector_left = HEADLESS_WINDOW.x - headless_panel_sizes(&config).inspector;
    // Панель заканчивается там, где начинается таймлайн со служебной полосой.
    let inspector_bottom = HEADLESS_WINDOW.y
        - config.layout.status_bar_height
        - headless_panel_sizes(&config).timeline;
    // Оставляем ручки, стоящие внутри полосы инспектора.
    let mut in_panel = knobs
        .into_iter()
        // Отбрасываем ручку слайдера зума: она нарисована в таймлайне ниже панели.
        .filter(|center| center.x >= inspector_left && center.y <= inspector_bottom);
    // Первая по порядку отрисовки ручка — слайдер «Scale»: он рисуется раньше поворота.
    in_panel
        .next()
        // Отсутствие ручки означает, что инспектор не нарисовал свойства клипа.
        .expect("инспектор рисует слайдер свойства выбранного клипа")
}

// Рекурсивно собираем центры ручек слайдеров: круг радиуса 6 цвета `slider_knob`.
fn collect_knobs(shape: &Shape, config: &AppConfig, out: &mut Vec<Pos2>) {
    // Разбираем фигуру по видам, которые могут нести ручку.
    match shape {
        // Круг ручки узнаём по цвету и радиусу, заданным контролом слайдера.
        Shape::Circle(circle)
            if circle.fill == config.theme.slider_knob && circle.radius == 6.0 =>
        {
            // Центр ручки и есть точка, по которой начинается перетаскивание.
            out.push(circle.center);
        }
        // Вложенный список фигур обходим по порядку.
        Shape::Vec(shapes) => {
            // Проходим по вложенным фигурам.
            for shape in shapes {
                // Спускаемся на уровень глубже.
                collect_knobs(shape, config, out);
            }
        }
        // Остальные фигуры ручек не несут.
        _ => {}
    }
}

// Рекурсивно собираем текст фигур кадра: панели вкладывают фигуры списком.
pub(super) fn collect_text(shape: &Shape, out: &mut Vec<String>) {
    // Разбираем фигуру по видам, которые несут текст.
    match shape {
        // Текстовая фигура отдаёт нарисованную строку.
        Shape::Text(text) => out.push(text.galley.text().to_string()),
        // Вложенный список фигур обходим по порядку.
        Shape::Vec(shapes) => {
            // Проходим по вложенным фигурам.
            for shape in shapes {
                // Спускаемся на уровень глубже.
                collect_text(shape, out);
            }
        }
        // Остальные фигуры текста не несут.
        _ => {}
    }
}

// Смоук полного кадра: рисуются все зоны, документ от отрисовки не меняется.
#[test]
fn full_frame_paints_every_panel_without_touching_document() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Запоминаем документ до отрисовки для честного сравнения.
    let document_before = app.document().clone();
    // Рисуем первый кадр и собираем его подписи.
    let first = run_headless_frame(&mut app);
    // Утверждаем, что каждая зона нарисовала свою подпись.
    for marker in PANEL_MARKERS {
        assert!(
            // Ищем точное совпадение подписи в кадре.
            first.iter().any(|text| text == marker),
            // Сообщаем, какая зона не нарисовалась.
            "кадр не нарисовал подпись {marker:?}"
        );
    }
    // Простая отрисовка не имеет права менять документ проекта.
    assert_eq!(app.document(), &document_before);
    // Рисуем второй кадр: панели обязаны только читать модель.
    let second = run_headless_frame(&mut app);
    // Документ остаётся тем же и после второго кадра.
    assert_eq!(app.document(), &document_before);
    // Подписи зон повторяются во втором кадре: вид не плывёт между кадрами.
    for marker in PANEL_MARKERS {
        assert!(
            // Ищем ту же подпись во втором кадре.
            second.iter().any(|text| text == marker),
            // Сообщаем, какая зона пропала во втором кадре.
            "второй кадр потерял подпись {marker:?}"
        );
    }
}

// Проверяем путь команды целиком: клик по кнопке панели меняет документ владельца.
#[test]
fn toolbar_click_changes_document_through_controller() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем его: без выделения удаление отклоняется с понятной причиной.
    app.state.select_clip(video_clip);
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели и запоминает геометрию тулбара.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Точку клика считаем до заимствования приложения: конфиг остаётся доступен по чтению.
    let delete_button = toolbar_button_center(&app.config, DELETE_BUTTON_INDEX);
    // Клик по кнопке удаления проходит путь панель → команда → документ.
    run_headless_click(&context, &mut app, delete_button);
    // Клип исчез из документа: команда дошла до владельца документа.
    assert!(app.document().clip(video_clip).is_none());
    // В документе остался только второй клип эталонного набора.
    assert_eq!(app.document().clip_count(), 1);
    // Выделение снято: интерфейс не держит идентификатор удалённого клипа.
    assert!(app.state.primary_clip().is_none());
    // Точку клика по кнопке маркера считаем так же заранее.
    let marker_button = toolbar_button_center(&app.config, MARKER_BUTTON_INDEX);
    // Клик по кнопке маркера ставит маркер в документ, а не в UI-состояние.
    run_headless_click(&context, &mut app, marker_button);
    // Маркер оказался содержимым проекта: его видит документ, а не панель.
    assert_eq!(app.document().markers().len(), 1);
}

// Проверяем путь клика по дорожкам целиком: клик по плашке выделяет клип по идентификатору,
// а клик по линейке двигает плейхед. Это сквозная проверка того, что действия дорожек
// доходят до слоя приложения, а не теряются внутри панели.
#[test]
fn timeline_clicks_reach_the_document_and_the_playhead() {
    // Открываем приложение с эталонным набором данных: длинный клип во всю ширину панели.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки и клип аудиодорожки по устойчивым идентификаторам.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    let audio_clip = app.document().tracks()[3].clips()[0].id();
    // Контекст один на все кадры: состояние нажатия и геометрия панелей живут в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели: по его фигурам считаются точки кликов.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Плашка видеоклипа и плашка аудиоклипа: их заливки заданы темой.
    let video_chip = clip_chip_center(&shapes, app.config.theme.clip_video)
        .expect("кадр нарисовал плашку видеоклипа");
    let audio_chip = clip_chip_center(&shapes, app.config.theme.clip_audio)
        .expect("кадр нарисовал плашку аудиоклипа");
    // Клик по плашке видеоклипа выделяет его по идентификатору.
    run_headless_click(&context, &mut app, video_chip);
    assert_eq!(app.state.primary_clip(), Some(video_clip));
    // Документ от выделения не меняется: выделение не содержимое файла проекта.
    assert!(app.document().clip(video_clip).is_some());
    // Клик по плашке аудиоклипа переводит выделение на него.
    run_headless_click(&context, &mut app, audio_chip);
    assert_eq!(app.state.primary_clip(), Some(audio_clip));
    // Клик по линейке переводит плейхед: точку берём в середине полосы времени.
    let ruler = ruler_band(&shapes, &app.config).expect("кадр нарисовал линейку");
    let ruler_click = Pos2::new(ruler.0 + (ruler.1 - ruler.0) * 0.5, ruler.2);
    run_headless_click(&context, &mut app, ruler_click);
    // Плейхед встал в середину проекта: время считает та же геометрия, что и для клипов.
    let playhead = app.state.player.playhead;
    let duration = app.document().content_duration();
    // Допуск один процент длительности: клик считается по пикселям панели.
    let half = duration.ticks() / 2;
    let tolerance = (duration.ticks() / 100).max(1);
    assert!(
        (playhead.ticks() - half).abs() <= tolerance,
        "плейхед встал на {playhead:?} вместо середины проекта"
    );
    // Клики по дорожкам не меняют сам документ: они меняют только выделение и плейхед.
    assert!(app.document().clip(video_clip).is_some());
    assert!(app.document().clip(audio_clip).is_some());
}

// Ищем центр плашки клипа по цвету её заливки: та же заливка отличает клип от фона дорожки.
pub(super) fn clip_chip_center(
    // Фигуры кадра.
    shapes: &[eframe::egui::epaint::ClippedShape],
    // Цвет заливки искомой плашки.
    fill: eframe::egui::Color32,
) -> Option<Pos2> {
    // Собираем прямоугольники плашек нужного цвета.
    let mut found = Vec::new();
    for clipped in shapes {
        collect_filled_rects(&clipped.shape, fill, &mut found);
    }
    // Берём самую широкую плашку: у длинного клипа она одна на дорожке.
    found
        .into_iter()
        .max_by(|left, right| left.width().total_cmp(&right.width()))
        // Центр плашки — точка клика.
        .map(|rect| rect.center())
}

// Отдаём прямоугольники всех плашек заданной заливки в порядке слева направо.
//
// Нужно тестам жестов: перетаскивание и обрезка адресуют конкретный клип, поэтому мало
// знать самую широкую плашку — нужен именно тот, чьи координаты проверяются.
pub(super) fn clip_chip_rects(
    // Фигуры кадра.
    shapes: &[eframe::egui::epaint::ClippedShape],
    // Цвет заливки искомых плашек.
    fill: eframe::egui::Color32,
) -> Vec<Rect> {
    // Собираем прямоугольники плашек нужного цвета.
    let mut found = Vec::new();
    for clipped in shapes {
        collect_filled_rects(&clipped.shape, fill, &mut found);
    }
    // Сортируем по горизонтали: клипы дорожки идут по времени.
    found.sort_by(|left, right| left.min.x.total_cmp(&right.min.x));
    // Возвращаем готовый список.
    found
}

// Рекурсивно собираем прямоугольники заданной заливки.
pub(super) fn collect_filled_rects(
    shape: &Shape,
    fill: eframe::egui::Color32,
    out: &mut Vec<Rect>,
) {
    match shape {
        // Заливка узнаётся по цвету темы.
        Shape::Rect(rect) if rect.fill == fill => out.push(rect.rect),
        // Вложенные списки фигур обходим по порядку.
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_filled_rects(nested, fill, out);
            }
        }
        // Остальные фигуры плашками не являются.
        _ => {}
    }
}

// Риска линейки: координата по горизонтали и вертикальные границы.
type TickShape = (f32, f32, f32);

// Отдаём горизонтальные границы полосы линейки и её середину по вертикали.
//
// Риски линейки узнаются не только по цвету, но и по общей нижней границе: они стоят
// в один ряд, а отрезки того же цвета в других панелях общего ряда не образуют.
pub(super) fn ruler_band(
    shapes: &[eframe::egui::epaint::ClippedShape],
    config: &AppConfig,
) -> Option<(f32, f32, f32)> {
    // Риски всех панелей: вертикальные отрезки цвета риски.
    let mut ticks = Vec::new();
    for clipped in shapes {
        collect_tick_shapes(&clipped.shape, config, &mut ticks);
    }
    // Группируем отрезки по общей нижней границе: риски линейки делят один низ.
    let mut bands: Vec<(f32, Vec<TickShape>)> = Vec::new();
    for tick in ticks {
        // Ищем полосу с тем же низом в пределах полутора точек.
        match bands
            .iter_mut()
            .find(|(bottom, _)| (bottom - tick.2).abs() < 1.5)
        {
            // Полоса нашлась: добавляем отрезок к ней.
            Some((_, group)) => group.push(tick),
            // Полосы нет: заводим новую.
            None => bands.push((tick.2, vec![tick])),
        }
    }
    // Полосой линейки считаем самую широкую группу: она идёт через всю панель.
    let widest = bands
        .into_iter()
        .map(|(_, group)| group)
        .max_by(|left, right| left.len().cmp(&right.len()))?;
    // Горизонтальные границы берём по крайним рискам полосы.
    let left = widest
        .iter()
        .map(|tick| tick.0)
        .fold(f32::INFINITY, f32::min);
    let right = widest
        .iter()
        .map(|tick| tick.0)
        .fold(f32::NEG_INFINITY, f32::max);
    // Верх полосы: по нему считается середина по вертикали.
    let top = widest
        .iter()
        .map(|tick| tick.1)
        .fold(f32::INFINITY, f32::min);
    let bottom = widest
        .iter()
        .map(|tick| tick.2)
        .fold(f32::NEG_INFINITY, f32::max);
    // Вертикаль клика: середина полосы линейки.
    Some((left, right, (top + bottom) / 2.0))
}

// Рекурсивно собираем риски линейки: координата и вертикальные границы.
pub(super) fn collect_tick_shapes(
    shape: &Shape,
    config: &AppConfig,
    out: &mut Vec<(f32, f32, f32)>,
) {
    match shape {
        // Риска линейки — вертикальный отрезок цвета риски.
        Shape::LineSegment { points, stroke }
            if (stroke.color == config.theme.text_secondary
                || stroke.color == config.theme.card_bg)
                && (points[0].x - points[1].x).abs() < 0.01 =>
        {
            out.push((
                points[0].x,
                points[0].y.min(points[1].y),
                points[0].y.max(points[1].y),
            ));
        }
        // Вложенные списки фигур обходим по порядку.
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_tick_shapes(nested, config, out);
            }
        }
        // Остальные фигуры рисками не являются.
        _ => {}
    }
}

// Собираем вертикальные отрезки заданного цвета: так ищется линия маркера на линейке.
//
// Маркер рисуется вертикальным отрезком своего цвета, поэтому его место находится по фигурам
// кадра, а не по предположению о геометрии панели.
pub(super) fn collect_vertical_lines(
    // Фигура кадра для обхода.
    shape: &Shape,
    // Цвет искомой линии.
    color: eframe::egui::Color32,
    // Найденные координаты: `x`, верх и низ отрезка.
    out: &mut Vec<(f32, f32, f32)>,
) {
    match shape {
        // Отрезок подходит, только если он вертикальный и нужного цвета.
        Shape::LineSegment { points, stroke }
            if stroke.color == color && (points[0].x - points[1].x).abs() < 0.01 =>
        {
            out.push((
                points[0].x,
                points[0].y.min(points[1].y),
                points[0].y.max(points[1].y),
            ));
        }
        // Вложенные списки фигур обходим по порядку.
        Shape::Vec(shapes) => {
            for nested in shapes {
                collect_vertical_lines(nested, color, out);
            }
        }
        // Остальные фигуры линиями маркера не являются.
        _ => {}
    }
}

// Проверяем путь отмены и повтора целиком: кнопки тулбара возвращают и повторяют удаление.
#[test]
fn history_buttons_restore_and_delete_the_clip_again() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Запоминаем диапазон клипа: после отмены он обязан вернуться прежним.
    let clip_range = app
        .document()
        .clip(video_clip)
        .expect("клип эталонного набора существует")
        .timeline();
    // Выделяем клип: без выделения удаление отклоняется с понятной причиной.
    app.state.select_clip(video_clip);
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели и запоминает геометрию тулбара.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Удаляем клип настоящим кликом по кнопке тулбара.
    let delete_button = toolbar_button_center(&app.config, DELETE_BUTTON_INDEX);
    run_headless_click(&context, &mut app, delete_button);
    // Клип исчез из документа.
    assert!(app.document().clip(video_clip).is_none());
    // Даём кадру устояться: кнопка отмены стала доступной только сейчас.
    settle_frame(&context, &mut app, 0.1);
    // Клик по кнопке отмены возвращает клип с прежним идентификатором.
    let undo_button = toolbar_button_center(&app.config, UNDO_BUTTON_INDEX);
    run_headless_click(&context, &mut app, undo_button);
    // Вернувшийся клип сохранил идентификатор и диапазон: история хранит снимок состояния.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип вернулся после отмены")
            .timeline(),
        clip_range
    );
    // Подпись служебной полосы объясняет, что сделала история.
    assert_eq!(app.state.last_notice.as_deref(), Some("Undo."));
    // Даём кадру устояться: кнопка повтора стала доступной после отмены.
    settle_frame(&context, &mut app, 0.3);
    // Клик по кнопке повтора снова удаляет клип: повтор идёт тем же путём.
    let redo_button = toolbar_button_center(&app.config, REDO_BUTTON_INDEX);
    run_headless_click(&context, &mut app, redo_button);
    // Клип снова исчез из документа.
    assert!(app.document().clip(video_clip).is_none());
}

// Проверяем, что погашенная кнопка истории не принимает клик.
#[test]
fn undo_button_is_inert_while_history_is_empty() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Запоминаем документ: погашенная кнопка не имеет права его менять.
    let document_before = app.document().clone();
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели и запоминает геометрию тулбара.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Клик по недоступной кнопке отмены не доходит до панели.
    let undo_button = toolbar_button_center(&app.config, UNDO_BUTTON_INDEX);
    run_headless_click(&context, &mut app, undo_button);
    // Ни документа, ни подписи кнопка не тронула: она недоступна, а не «сделала no-op».
    assert_eq!(app.document(), &document_before);
    assert!(app.state.last_notice.is_none());
    // Для сравнения: тот же путь напрямую честно объясняет, что отменять нечего.
    app.apply_actions(vec![EditorAction::Undo]);
    // Подпись появилась: доступный маршрут не молчит.
    assert_eq!(app.state.last_notice.as_deref(), Some("Nothing to undo."));
}

// Проверяем, что Escape возвращает документ к состоянию до начала жеста.
#[test]
fn escape_cancels_the_document_gesture() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Запоминаем стиль до жеста: Escape обязан вернуть именно его.
    let style_before = app
        .document()
        .clip(video_clip)
        .expect("клип эталонного набора существует")
        .style()
        .clone();
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Открываем жест тем же действием, которое отправляет панель инспектора.
    app.apply_actions(vec![EditorAction::BeginGesture]);
    // Готовим изменённый стиль: его отправит промежуточное обновление жеста.
    let mut dragged = style_before.clone();
    dragged.scale = 150.0;
    // Обновление жеста меняет документ живым предпросмотром.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SetClipStyle {
        clip: video_clip,
        style: dragged,
    })]);
    // Предпросмотр виден документу сразу.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип эталонного набора существует")
            .style()
            .scale,
        150.0
    );
    // Escape приходит настоящим событием клавиатуры в кадре.
    let _ = run_frame(&context, &mut app, key_press(Key::Escape), 0.1);
    // Документ вернулся к состоянию до жеста целиком.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип эталонного набора существует")
            .style(),
        &style_before
    );
    // Жест закрыт.
    assert!(!app.controller.gesture_active());
    // Записи истории Escape не оставил.
    assert!(!app.controller.can_undo());
}

// Проверяем путь жеста целиком: настоящее перетаскивание слайдера даёт одну запись истории.
#[test]
fn slider_drag_previews_live_and_records_one_entry() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Запоминаем стиль до жеста: он обязан вернуться после одной отмены.
    let style_before = app
        .document()
        .clip(video_clip)
        .expect("клип эталонного набора существует")
        .style()
        .clone();
    // Контекст один на все кадры: состояние перетаскивания живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели и рисует слайдеры инспектора.
    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Ручку слайдера находим по нарисованным фигурам, а не по угаданным координатам.
    let knob = inspector_slider_knob(&first_frame.shapes, &app.config);
    // Нажимаем кнопку на ручке: без движения значение ещё не меняется.
    let _ = run_frame(&context, &mut app, pointer_events(knob, true), 0.05);
    // Собираем значения документа на каждом шаге перетаскивания.
    let mut preview_values = Vec::new();
    // Ведём мышь четырьмя шагами вправо внутри дорожки слайдера.
    for step in 1..=4 {
        // Точка кадра: смещение остаётся внутри дорожки шириной 118 пикселей.
        let at = Pos2::new(knob.x + 10.0 * step as f32, knob.y);
        // Двигаем указатель с зажатой кнопкой мыши.
        let _ = run_frame(
            &context,
            &mut app,
            vec![Event::PointerMoved(at)],
            0.05 + 0.01 * f64::from(step),
        );
        // Снимаем значение свойства прямо из документа: предпросмотр не ждёт отпускания.
        preview_values.push(
            app.document()
                .clip(video_clip)
                .expect("клип ещё в документе")
                .style()
                .scale,
        );
        // Пока жест открыт, кнопки истории погашены: записи ещё нет.
        assert!(!app.controller.can_undo());
    }
    // Предпросмотр дошёл до документа уже во время перетаскивания.
    assert_ne!(preview_values.last(), Some(&style_before.scale));
    // Обновлений было несколько: значения разных кадров отличаются.
    let distinct = {
        // Копируем снятые значения и упорядочиваем их, чтобы посчитать повторы.
        let mut values = preview_values.clone();
        // Сортировка чисел не требует сравнения с плавающей точкой через `partial_cmp`.
        values.sort_by(f32::total_cmp);
        // После сортировки одинаковые значения стоят рядом.
        values.dedup();
        // Число разных значений и есть число заметных шагов предпросмотра.
        values.len()
    };
    // Живой предпросмотр менялся больше одного раза, а не одним скачком.
    assert!(
        distinct > 1,
        "предпросмотр обновился один раз вместо нескольких"
    );
    // Отпускаем кнопку мыши: жест подтверждается панелью.
    let release = Pos2::new(knob.x + 40.0, knob.y);
    let _ = run_frame(&context, &mut app, pointer_events(release, false), 0.2);
    // Жест закрыт.
    assert!(!app.controller.gesture_active());
    // Перетаскивание действительно изменило свойство клипа.
    assert_ne!(
        app.document()
            .clip(video_clip)
            .expect("клип ещё в документе")
            .style()
            .scale,
        style_before.scale
    );
    // Весь жест стал одной записью истории.
    assert!(app.controller.can_undo());
    // Одна отмена возвращает прежний стиль целиком.
    app.apply_actions(vec![EditorAction::Undo]);
    // Стиль совпадает с состоянием до жеста.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип ещё в документе")
            .style(),
        &style_before
    );
    // Больше отменять нечего: запись была ровно одна.
    assert!(!app.controller.can_undo());
}

// Проверяем поведение при потере фокуса окна: жест подтверждается, а не теряется.
#[test]
fn focus_loss_commits_the_open_gesture() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Запоминаем стиль до жеста: после одной отмены он обязан вернуться.
    let style_before = app
        .document()
        .clip(video_clip)
        .expect("клип эталонного набора существует")
        .style()
        .clone();
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Открываем жест и отправляем промежуточное обновление.
    app.apply_actions(vec![EditorAction::BeginGesture]);
    // Готовим изменённый стиль: его отправит промежуточное обновление жеста.
    let mut dragged = style_before.clone();
    dragged.scale = 150.0;
    // Обновление жеста меняет документ живым предпросмотром.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::SetClipStyle {
        clip: video_clip,
        style: dragged,
    })]);
    // Кадр без фокуса: интеграция сообщила, что окно потеряло фокус.
    let _ = run_frame_output(
        &context,
        &mut app,
        RawInput {
            // Фокус потерян: отпускание кнопки мыши могло не дойти до панели.
            focused: false,
            // Остальной ввод такой же, как в обычном кадре.
            ..raw_input(Vec::new(), 0.1)
        },
    );
    // Жест подтверждён, а не потерян: значение, до которого довели, осталось в документе.
    assert!(!app.controller.gesture_active());
    // В истории появилась одна запись.
    assert!(app.controller.can_undo());
    // Предпросмотр дошёл до документа со своим значением.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип эталонного набора существует")
            .style()
            .scale,
        150.0
    );
    // Одна отмена возвращает состояние до жеста целиком.
    app.apply_actions(vec![EditorAction::Undo]);
    // Стиль совпадает с исходным.
    assert_eq!(
        app.document()
            .clip(video_clip)
            .expect("клип эталонного набора существует")
            .style(),
        &style_before
    );
}

// Проверяем, что каждый набор данных доходит до отрисовки без паники.
#[test]
fn every_fixture_renders_its_document() {
    // Перебираем все наборы шага подготовки.
    for id in FixtureId::ALL {
        // Открываем приложение с этим набором данных.
        let mut app = EditorApp::for_tests_with_fixture(AppConfig::default(), Fixture::load(id));
        // Рисуем полный кадр и собираем подписи.
        let texts = run_headless_frame(&mut app);
        // Статусная полоса берёт настройки, дорожки и клипы прямо из документа набора.
        let expected = format!(
            // Шаблон совпадает с подписью служебной полосы.
            "{}   Tracks: {}   Clips: {}",
            // Подставляем настройки проекта из документа.
            app.document().settings().label(),
            // Подставляем число дорожек набора.
            app.document().tracks().len(),
            // Подставляем число клипов набора.
            app.document().clip_count(),
        );

        // Утверждаем, что данные набора действительно попали в кадр.
        assert!(
            // Ищем подпись состава проекта в кадре.
            texts.iter().any(|text| text == &expected),
            // Сообщаем, какой набор не показал свой состав.
            "набор {} не показал состав проекта в кадре",
            id.token()
        );
    }
}
// Набор 29.97 fps проходит полное приложение: статус, transport action и точный кадр совпадают.
#[test]
fn fractional_fixture_uses_exact_transport_time_in_the_application() {
    // Открываем приложение через тот же fixture route, что нативный запуск.
    let mut app = EditorApp::for_tests_with_fixture(
        AppConfig::default(),
        Fixture::load(FixtureId::FractionalFrameRate),
    );
    // Первый настоящий кадр рисует полную подпись документа в служебной полосе.
    let texts = run_headless_frame(&mut app);
    // Пользователь видит честную частоту проекта в той же полной строке, что у реального окна.
    assert!(
        texts
            .iter()
            .any(|text| text == "1920×1080 29.97fps   Tracks: 1   Clips: 1")
    );
    // Кнопка покадрового шага идёт тем же transport boundary, что и preview UI.
    app.apply_transport_action(TransportAction::StepFrames(1));
    // Один 30000/1001 кадр занимает ровно 1_177_176 тиков и не равен 30fps шагу 1_176_000.
    assert_eq!(app.state.player.playhead, Time::from_ticks(1_177_176));
}

// Собираем событие ввода текста: так набирается число в поле значения.
pub(super) fn text_input(text: &str) -> Vec<Event> {
    // Текстовое событие приходит от клавиатуры и вставки и попадает в поле с фокусом.
    vec![Event::Text(text.to_owned())]
}

// Ищем числовые поля кадра в порядке отрисовки: по ним тесты нажимают на значение свойства.
// Поле рисует свой фон тем же цветом, что и остальные поля ввода, и имеет размер значения.
pub(super) fn number_field_centers(
    // Фигуры кадра.
    shapes: &[eframe::egui::epaint::ClippedShape],
    // Конфиг нужен для цвета поля и границ правой панели.
    config: &AppConfig,
) -> Vec<Pos2> {
    // Ширина числового поля значения: её задаёт строка свойства.
    const FIELD_WIDTH: f32 = 58.0;
    // Высота поля значения.
    const FIELD_HEIGHT: f32 = 20.0;
    // Собираем центры всех полей кадра.
    let mut centers = Vec::new();
    // Обходим фигуры верхнего уровня.
    for clipped in shapes {
        // Вложенные списки фигур разбираются рекурсивно.
        collect_field_rects(&clipped.shape, config, &mut centers);
    }
    // Правая панель свойств занимает полосу у правого края окна.
    let inspector_left = HEADLESS_WINDOW.x - headless_panel_sizes(&config).inspector;
    // Оставляем поля, стоящие внутри полосы инспектора: так исключается строка поиска библиотеки.
    centers
        .into_iter()
        .filter(|rect| {
            // Размер поля значения отсекает строку поиска и другие поля ввода.
            (rect.width() - FIELD_WIDTH).abs() < 0.5 && (rect.height() - FIELD_HEIGHT).abs() < 0.5
                // Поле должно стоять в правой панели свойств.
                && rect.center().x >= inspector_left
        })
        // Точкой нажатия становится центр поля.
        .map(|rect| rect.center())
        .collect()
}

// Рекурсивно собираем прямоугольники заливки полей значения.
fn collect_field_rects(shape: &Shape, config: &AppConfig, out: &mut Vec<Rect>) {
    // Разбираем фигуру по видам, которые могут нести фон поля.
    match shape {
        // Заливка поля узнаётся по цвету фона полей ввода из темы.
        Shape::Rect(rect) if rect.fill == config.theme.field_bg => {
            // Запоминаем прямоугольник: размер проверит вызывающий код.
            out.push(rect.rect);
        }
        // Вложенный список фигур обходим по порядку.
        Shape::Vec(shapes) => {
            // Проходим по вложенным фигурам.
            for shape in shapes {
                // Спускаемся на уровень глубже.
                collect_field_rects(shape, config, out);
            }
        }
        // Остальные фигуры фона поля не несут.
        _ => {}
    }
}

// Открываем набор числа в поле: клик по полю, затем кадр с полем ввода.
pub(super) fn open_number_field(context: &Context, app: &mut EditorApp, at: Pos2, time: f64) {
    // Клик по полю просит фокус: набор начинается со следующего кадра.
    run_headless_click(context, app, at);
    // Кадр набора рисует текстовый ввод вместо значения.
    let _ = run_frame(context, app, Vec::new(), time);
}

// Читаем положение клипа по горизонтали: его правит поле «Position X».
fn clip_position(
    controller: &crate::editor::EditorController,
    clip: crate::model::ids::ClipId,
) -> f32 {
    // Стиль клипа существует, пока клип есть в документе.
    controller
        .document()
        .clip(clip)
        .expect("клип остаётся в документе")
        .style()
        .pos_x
}

// Проверяем путь числового поля целиком: набор подтверждается Enter и меняет документ один раз.
#[test]
fn numeric_field_typing_changes_the_document_once() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Запоминаем положение до правки: его обязана вернуть отмена.
    let position_before = clip_position(&app.controller, video_clip);
    // Контекст один на все кадры: фокус и состояние набора живут в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели и рисует числовые поля.
    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Поля идут в порядке отрисовки: масштаб, положение X, положение Y, поворот.
    let fields = number_field_centers(&first_frame.shapes, &app.config);
    // Строка положения рисует два поля: масштаб выше, поворот ниже.
    assert!(fields.len() >= 2, "инспектор рисует поля положения по осям");
    // Поле положения по горизонтали идёт вторым в порядке отрисовки.
    let position_x = fields[1];
    // Клик по полю открывает набор числа.
    open_number_field(&context, &mut app, position_x, 0.1);
    // Набираем новое число клавишами и подтверждаем его Enter.
    let _ = run_frame(&context, &mut app, text_input("250"), 0.2);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.25);
    // Документ получил ровно введённое значение, а не округлённое слайдером.
    assert_eq!(clip_position(&app.controller, video_clip), 250.0);
    // Подтверждённый набор стал одной записью истории.
    assert!(app.controller.can_undo());
    // Отмена возвращает прежнее положение и не оставляет записей.
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(clip_position(&app.controller, video_clip), position_before);
    assert!(!app.controller.can_undo());
}

// Проверяем, что Escape возвращает прежнее значение и не меняет документ.
#[test]
fn numeric_field_escape_keeps_the_previous_value() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Запоминаем положение до правки.
    let position_before = clip_position(&app.controller, video_clip);
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели и рисует числовые поля.
    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Поле положения по горизонтали.
    let position_x = number_field_centers(&first_frame.shapes, &app.config)[1];
    // Открываем набор и набираем другое число.
    open_number_field(&context, &mut app, position_x, 0.1);
    // Набор виден полю, но документ его ещё не видел.
    let _ = run_frame(&context, &mut app, text_input("320"), 0.2);
    // Escape отказывается от набора.
    let _ = run_frame(&context, &mut app, key_press(Key::Escape), 0.25);
    // Документ остался прежним: набор до подтверждения его не касается.
    assert_eq!(clip_position(&app.controller, video_clip), position_before);
    // История тоже пуста: отменять нечего.
    assert!(!app.controller.can_undo());
}

// Проверяем, что Delete с клавиатуры проходит тот же application route, что и действие редактора.
#[test]
fn delete_shortcut_matches_the_shared_editor_action_route() {
    let mut routed = EditorApp::for_tests(AppConfig::default());
    let mut shortcut = EditorApp::for_tests(AppConfig::default());
    let clip = routed.document().tracks()[2].clips()[0].id();
    routed.state.select_clip(clip);
    shortcut.state.select_clip(clip);

    let direct_context = Context::default();
    routed.invoke_editor_action(EditorActionRequest::DeletePrimaryClip, &direct_context);

    shortcut
        .state
        .activate_input_zone(EditorInputZone::Timeline);
    let shortcut_context = Context::default();
    let _ = run_frame(
        &shortcut_context,
        &mut shortcut,
        key_press(Key::Delete),
        0.0,
    );

    assert_eq!(shortcut.document(), routed.document());
    assert!(shortcut.document().clip(clip).is_none());
}

// Проверяем путь Ctrl+B целиком: shortcut и вызов editor-action получают одинаковый linked plan.
#[test]
fn split_shortcut_matches_the_shared_editor_action_route() {
    let mut routed = EditorApp::for_tests(AppConfig::default());
    let mut shortcut = EditorApp::for_tests(AppConfig::default());
    let clip = routed.document().tracks()[2].clips()[0].id();
    let clips_before = routed.document().clip_count();
    let split_at = Time::try_from_secs_f64(2.0).expect("время разреза представимо");
    routed.state.select_clip(clip);
    shortcut.state.select_clip(clip);
    routed.state.player.playhead = split_at;
    shortcut.state.player.playhead = split_at;

    let direct_context = Context::default();
    routed.invoke_editor_action(EditorActionRequest::SplitPrimaryClip, &direct_context);

    shortcut
        .state
        .activate_input_zone(EditorInputZone::Timeline);
    let shortcut_context = Context::default();
    let _ = run_frame(
        &shortcut_context,
        &mut shortcut,
        vec![Event::Key {
            key: Key::B,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }],
        0.0,
    );

    assert_eq!(shortcut.document(), routed.document());
    assert_eq!(shortcut.document().clip_count(), clips_before + 1);
}

// Проверяем полный Copy → Delete → Paste: clipboard не держит ссылку на удалённый исходный ID.
#[test]
fn paste_keeps_a_model_fragment_after_the_source_clip_was_deleted() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    let count_before = app.document().clip_count();
    app.state.select_clip(clip);
    let context = Context::default();

    app.invoke_editor_action(EditorActionRequest::CopySelection, &context);
    app.state.player.playhead = app.document().clip(clip).unwrap().end();
    app.invoke_editor_action(EditorActionRequest::DeletePrimaryClip, &context);
    app.invoke_editor_action(EditorActionRequest::PasteAtPlayhead, &context);

    assert_eq!(app.document().clip_count(), count_before);
    assert!(app.document().clip(clip).is_none());
    assert!(app.controller.can_undo());
}

// Проверяем, что text focus удерживает Delete, а modal удерживает Space и закрывается Escape.
#[test]
fn text_input_and_modal_block_document_shortcuts() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();
    let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let position_x = number_field_centers(&first.shapes, &app.config)[1];
    open_number_field(&context, &mut app, position_x, 0.1);
    let _ = run_frame(&context, &mut app, key_press(Key::Delete), 0.2);
    assert!(app.document().clip(clip).is_some());

    app.state.activate_input_zone(EditorInputZone::Preview);
    app.state.set_shortcuts_open(true);
    let _ = run_frame(&context, &mut app, key_press(Key::Space), 0.3);
    assert!(!app.state.player.is_playing);
    let _ = run_frame(&context, &mut app, key_press(Key::Escape), 0.4);
    assert!(!app.state.shortcuts_open());
}

// Правый клик по невыбранному клипу обязан адресовать меню его ID, а не прежнему selection.
#[test]
fn context_click_selects_the_clip_under_the_pointer() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let target = app.document().tracks()[2].clips()[0].id();
    let other = app.document().tracks()[3].clips()[0].id();
    app.state.select_clip(other);
    let context = Context::default();
    let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let point = clip_chip_center(&first.shapes, app.config.theme.clip_video)
        .expect("плашка video clip нарисована");
    let right_press = vec![
        Event::PointerMoved(point),
        Event::PointerButton {
            pos: point,
            button: PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
    ];
    let _ = run_frame(&context, &mut app, right_press, 0.1);
    let right_release = vec![
        Event::PointerMoved(point),
        Event::PointerButton {
            pos: point,
            button: PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ];
    let _ = run_frame(&context, &mut app, right_release, 0.2);

    assert_eq!(app.state.primary_clip(), Some(target));
    assert!(app.document().clip(target).is_some());
    assert!(app.document().clip(other).is_some());
}

// Проверяем, что недописанное число и повтор значения не меняют документ.
#[test]
fn numeric_field_ignores_incomplete_and_repeated_input() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Запоминаем положение до правки.
    let position_before = clip_position(&app.controller, video_clip);
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели и рисует числовые поля.
    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Поле положения по горизонтали.
    let position_x = number_field_centers(&first_frame.shapes, &app.config)[1];
    // Открываем набор и оставляем незаконченную форму числа: одного минуса мало.
    open_number_field(&context, &mut app, position_x, 0.1);
    let _ = run_frame(&context, &mut app, text_input("-"), 0.2);
    // Enter на недописанном числе документ не меняет.
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.25);
    // Значение осталось прежним, истории не прибавилось.
    assert_eq!(clip_position(&app.controller, video_clip), position_before);
    assert!(!app.controller.can_undo());
    // Повторяем то же самое значение: оно уже стоит в документе.
    open_number_field(&context, &mut app, position_x, 0.3);
    let _ = run_frame(&context, &mut app, text_input("0"), 0.35);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.4);
    // Повтор значения не считается изменением и не создаёт запись истории.
    assert_eq!(clip_position(&app.controller, video_clip), position_before);
    assert!(!app.controller.can_undo());
}

// Проверяем, что перетаскивание поля даёт живой предпросмотр и одну запись истории.
#[test]
fn numeric_field_drag_previews_live_and_records_one_entry() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Запоминаем положение до жеста: его обязана вернуть одна отмена.
    let position_before = clip_position(&app.controller, video_clip);
    // Контекст один на все кадры: состояние перетаскивания живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели и рисует числовые поля.
    let first_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Поле положения по горизонтали.
    let position_x = number_field_centers(&first_frame.shapes, &app.config)[1];
    // Нажимаем на поле: без движения значение ещё не меняется.
    let _ = run_frame(&context, &mut app, pointer_events(position_x, true), 0.05);
    // Ведём мышь вправо тремя шагами: каждый шаг обновляет предпросмотр.
    for step in 1..=3 {
        // Точка кадра: шаг в двенадцать пикселей при четырёх пикселях на шаг значения.
        let at = Pos2::new(position_x.x + 12.0 * step as f32, position_x.y);
        // Двигаем указатель с зажатой кнопкой мыши.
        let _ = run_frame(
            &context,
            &mut app,
            vec![Event::PointerMoved(at)],
            0.05 + 0.01 * f64::from(step),
        );
        // Пока жест открыт, записи истории ещё нет: значение остаётся предпросмотром.
        assert!(!app.controller.can_undo());
    }
    // Предпросмотр действительно дошёл до документа во время перетаскивания.
    assert_ne!(clip_position(&app.controller, video_clip), position_before);
    // Отпускаем кнопку мыши: жест подтверждается панелью.
    let release = Pos2::new(position_x.x + 40.0, position_x.y);
    let _ = run_frame(&context, &mut app, pointer_events(release, false), 0.2);
    // Жест закрыт.
    assert!(!app.controller.gesture_active());
    // Сорок пикселей по четыре на шаг — это десять пикселей кадра при шаге поля в один пиксель.
    assert_eq!(
        clip_position(&app.controller, video_clip),
        position_before + 10.0
    );
    // Весь жест стал одной записью истории.
    assert!(app.controller.can_undo());
    // Одна отмена возвращает прежнее положение целиком.
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(clip_position(&app.controller, video_clip), position_before);
    assert!(!app.controller.can_undo());
}

// Проверяем, что дробная скорость показывается и хранится без округления до целого.
#[test]
fn speed_field_keeps_fractional_multiplier() {
    // Открываем приложение с эталонным набором данных.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Берём клип видеодорожки эталонного набора по устойчивому идентификатору.
    let video_clip = app.document().tracks()[2].clips()[0].id();
    // Выделяем клип: инспектор показывает свойства именно его.
    app.state.select_clip(video_clip);
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает capability-aware секции inspector.
    let _ = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Скорость идёт после visual-секций и достигается настоящей вертикальной прокруткой панели.
    let over_inspector = Pos2::new(HEADLESS_WINDOW.x - 150.0, 220.0);
    let wheel = vec![
        Event::PointerMoved(over_inspector),
        Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -900.0),
            phase: TouchPhase::Move,
            modifiers: Modifiers::default(),
        },
    ];
    let _ = run_frame(&context, &mut app, wheel, 0.1);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.15);
    // Ищем поле рядом с реальной подписью секции, а не по позиции в списке всех контролов.
    let speed_frame = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.2));
    let speed_label = text_center(&speed_frame.shapes, "Constant speed")
        .expect("прокрутка открывает строку постоянной скорости");
    let speed_field = number_field_centers(&speed_frame.shapes, &app.config)
        .into_iter()
        .min_by(|left, right| {
            (left.y - speed_label.y)
                .abs()
                .total_cmp(&(right.y - speed_label.y).abs())
        })
        .expect("строка скорости рисует числовое поле");
    // Открываем набор: клик по полю просит фокус, следующий кадр показывает текстовый ввод.
    open_number_field(&context, &mut app, speed_field, 0.3);
    // Вводим половинную скорость: 0.5x не должна округлиться до 0 или 1.
    let _ = run_frame(&context, &mut app, text_input("0.5"), 0.35);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.4);
    // Документ получил точный множитель.
    let multiplier = app
        .document()
        .clip(video_clip)
        .expect("клип остаётся в документе")
        .speed()
        .multiplier();
    assert_eq!(multiplier, 0.5);
    // Кадр показывает значение с сотыми долями, а не округлённое до целого.
    let texts = run_frame(&context, &mut app, Vec::new(), 0.45);
    assert!(
        texts.iter().any(|text| text == "0.5x"),
        "кадр не показал дробную скорость: {texts:?}"
    );
    // Половина скорости показывается так же честно.
    open_number_field(&context, &mut app, speed_field, 0.5);
    let _ = run_frame(&context, &mut app, text_input("0.5"), 0.55);
    let _ = run_frame(&context, &mut app, key_press(Key::Enter), 0.6);
    // Документ получил половину скорости.
    let multiplier = app
        .document()
        .clip(video_clip)
        .expect("клип остаётся в документе")
        .speed()
        .multiplier();
    assert_eq!(multiplier, 0.5);
    // Кадр показывает 0.5x, а не 1x.
    let texts = run_frame(&context, &mut app, Vec::new(), 0.65);
    assert!(
        texts.iter().any(|text| text == "0.5x"),
        "кадр не показал половину скорости: {texts:?}"
    );
}
