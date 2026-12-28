//! Тесты жестов таймлайна сквозным путём: панель → действие → документ.
//!
//! Проверяется то, что видит пользователь: клип переезжает и остаётся на новом месте после одной
//! отмены, край клипа обрезается, рамка выделяет то, что задела, Escape возвращает документ,
//! а скраббинг ведёт плейхед по линейке. Ввод вводится настоящими событиями egui, а плашки
//! ищутся по фигурам кадра, поэтому тест не знает про внутреннее устройство панели.

// Импортируем помощники кадров: тесты идут тем же путём, что окно.
use super::EditorApp;
use super::tests::{
    clip_chip_rects, pointer_events, raw_input, ruler_band, run_frame, run_frame_output,
    run_headless_click,
};
use crate::test_support::DirectEdits;
// Импортируем конфиг приложения: цвета плашек и подписи берутся из него.
use crate::config::AppConfig;
// Импортируем типы документа: тестовые документы собираются настоящими командами.
use crate::model::ids::{ClipId, TrackId};
use crate::model::media::MediaKind;
use crate::model::project::{ClipSpec, Project, Speed, TrackKind};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};
use egui::{Context, Event, Key, Modifiers, Pos2};

// Выключаем режимы шага 11: без прилипания и магнита жест ведёт себя ровно как на шаге 10.
//
// Это не обход проверок, а часть приёмки: шаг 10 описан без магнита и прилипания, поэтому его
// критерии проверяются при выключенных переключателях. Что эти режимы действительно меняют
// поведение, проверяют тесты шага 11 ниже — с теми же переключателями во включённом состоянии.
pub(super) fn without_step_eleven_modes(app: &mut EditorApp) {
    // Прилипание выключается тем же переключателем, что и кнопка тулбара.
    app.state.timeline.toggle_snapping();
    // Магнит главной дорожки тоже выключен: соседи остаются на месте.
    app.state.timeline.toggle_main_magnet();
}

// Секунды сценария теста в точное время документа.
pub(super) fn secs(value: f64) -> Time {
    // Ошибка перевода означает ошибку теста.
    Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
}

// Собираем документ с одним видеоклипом на главной дорожке.
//
// Параметры задают интервал клипа, точку входа в материал, длительность материала и скорость:
// из них собираются сценарии перемещения и обрезки.
pub(super) fn project_with_clip(
    // Интервал клипа на таймлайне.
    timeline: (f64, f64),
    // Точка входа в материал.
    source_start: f64,
    // Полная длительность материала.
    source_duration: f64,
    // Скорость клипа.
    speed: f32,
) -> (Project, TrackId, ClipId) {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Видеодорожка несёт клип.
    let track = project.add_track(TrackKind::Video, "V1");
    // Источник материала нужной длительности.
    let source = project
        .add_media_source("Shot", MediaKind::Video, secs(source_duration))
        .expect("источник теста добавляется");
    // Описание клипа: интервал, точка входа и скорость заданы сценарием.
    let spec = ClipSpec::media(
        "Shot",
        source,
        TimeRange::new(secs(timeline.0), secs(timeline.1)).expect("интервал клипа верен"),
        secs(source_start),
        Speed::from_multiplier(speed).expect("скорость теста задана верно"),
    );
    // Клип встаёт на дорожку.
    let clip = project
        .add_clip(track, spec)
        .expect("клип теста добавляется");
    // Возвращаем документ вместе с дорожкой и клипом.
    (project, track, clip)
}

// Добавляем клип в конце проекта: он задаёт длительность и держит плашки от кромки окна.
//
// Проект вписывается в ширину области времени, поэтому один короткий клип занял бы всю ширину
// и упёрся бы в кромку окна, где у окна живёт зона изменения размера.
fn add_tail_clip(
    // Документ, которому нужен завершающий клип.
    project: &mut Project,
) {
    // Дорожка видеоклипов: она уже создана сценарием.
    let track = project
        .tracks()
        .first()
        .map(|track| track.id())
        .expect("дорожка сценария существует");
    // Источник завершающего клипа.
    let source = project
        .add_media_source("Tail", MediaKind::Video, secs(20.0))
        .expect("источник теста добавляется");
    // Описание завершающего клипа: он стоит в конце проекта.
    let spec = ClipSpec::media(
        "Tail",
        source,
        TimeRange::new(secs(15.0), secs(20.0)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Клип встаёт на ту же дорожку.
    project
        .add_clip(track, spec)
        .expect("завершающий клип добавляется");
}

// Собираем документ с двумя видеоклипами на одной дорожке.
pub(super) fn project_with_two_clips(
    // Интервал первого клипа.
    first: (f64, f64),
    // Интервал второго клипа.
    second: (f64, f64),
) -> (Project, TrackId, ClipId, ClipId) {
    // Начинаем с одного клипа.
    let (mut project, track, first_clip) = project_with_clip(first, 0.0, 30.0, 1.0);
    // Второму клипу нужен свой источник: материал у клипов разный.
    let source = project
        .add_media_source("Second", MediaKind::Video, secs(30.0))
        .expect("второй источник теста добавляется");
    // Описание второго клипа.
    let spec = ClipSpec::media(
        "Second",
        source,
        TimeRange::new(secs(second.0), secs(second.1)).expect("интервал клипа верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Второй клип встаёт на ту же дорожку.
    let second_clip = project
        .add_clip(track, spec)
        .expect("второй клип теста добавляется");
    // Возвращаем документ вместе с дорожкой и обоими клипами.
    (project, track, first_clip, second_clip)
}

// Ведём курсор от точки нажатия до заданной точки за несколько кадров, не отпуская кнопку.
//
// Промежуточные кадры нужны потому, что egui отличает перетаскивание от клика по движению:
// без них панель увидела бы обычный клик и не начала жест.
pub(super) fn drag_steps(
    // Контекст окна: он один на все кадры взаимодействия.
    context: &Context,
    // Приложение под тестом.
    app: &mut EditorApp,
    // Точка нажатия.
    from: Pos2,
    // Точка, до которой ведут курсор.
    to: Pos2,
) {
    // Нажатие начинает жест.
    run_frame(context, app, pointer_events(from, true), 1.0);
    // Движение идёт шагами: каждый шаг — кадр живого предпросмотра.
    for step in 1..=3 {
        // Доля пути между точками.
        let ratio = step as f32 / 3.0;
        // Промежуточная точка курсора.
        let at = Pos2::new(
            from.x + (to.x - from.x) * ratio,
            from.y + (to.y - from.y) * ratio,
        );
        // Кадр движения: только перемещение курсора.
        run_frame(
            context,
            app,
            vec![Event::PointerMoved(at)],
            1.0 + 0.01 * step as f64,
        );
    }
}

// Тянем клип от точки нажатия до точки отпускания за несколько кадров.
pub(super) fn drag_from_to(
    // Контекст окна: он один на все кадры взаимодействия.
    context: &Context,
    // Приложение под тестом.
    app: &mut EditorApp,
    // Точка нажатия.
    from: Pos2,
    // Точка отпускания.
    to: Pos2,
) {
    // Ведём курсор к точке отпускания.
    drag_steps(context, app, from, to);
    // Отпускание подтверждает жест.
    run_frame(context, app, pointer_events(to, false), 1.1);
}

// Рисуем кадр раскладки и отдаём прямоугольники плашек видеоклипов слева направо.
pub(super) fn video_chips(
    // Контекст окна.
    context: &Context,
    // Приложение под тестом.
    app: &mut EditorApp,
) -> Vec<egui::Rect> {
    // Первый кадр раскладывает панели: по его фигурам считаются точки жестов.
    let shapes = run_frame_output(context, app, raw_input(Vec::new(), 0.0)).shapes;
    // Возвращаем плашки видеоклипов в порядке времени.
    clip_chip_rects(&shapes, app.config.theme.clip_video)
}

// Проверяем приёмку перемещения: клип переезжает, курсор уходит за плашку, отмена одна.
#[test]
fn dragging_a_clip_moves_it_and_records_one_undo() {
    // Документ с одним клипом в начале проекта.
    let (project, _track, clip) = project_with_clip((0.0, 4.0), 0.0, 4.0, 1.0);
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    // Свободный перенос: магнит сам решал бы, где стоять единственному клипу.
    app.state.timeline.toggle_main_magnet();
    let context = Context::default();
    // Берём плашку клипа: проект вписан, клип занимает ширину области времени.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал плашку клипа");
    // Точка нажатия — середина плашки: за неё клип перетаскивают.
    let press = chip.center();
    // Отпускание — за правым краем плашки: курсор уходит за исходную плашку.
    let release = Pos2::new(chip.max.x + 40.0, chip.center().y);
    // Тянем клип вправо.
    drag_from_to(&context, &mut app, press, release);
    // Жест закончился: транзакция закрыта.
    assert!(!app.controller.gesture_active(), "жест остался открытым");
    // Клип действительно переехал вправо.
    //
    // Точное расстояние здесь не проверяется: курсор уходит за область времени, и вид
    // подкручивает автопрокрутка (`follow_pointer_edges`), поэтому конец пути зависит от неё.
    // Совпадение места с курсором проверяет приёмка магнита: там курсор остаётся в области.
    let moved = app
        .document()
        .clip(clip)
        .expect("клип остался в документе")
        .start();
    assert!(moved > secs(0.0), "клип не сдвинулся: {moved:?}");
    // Переезд дал ровно одну запись истории.
    assert!(app.controller.can_undo(), "переезд не записался в историю");
    // Отмена идёт через контроллер: панель не имеет своего пути к истории.
    app.controller.undo().expect("отмена проходит");
    // Клип вернулся в начало проекта.
    assert_eq!(
        app.document().clip(clip).map(|clip| clip.start()),
        Some(secs(0.0)),
        "отмена не вернула клип на прежнее место"
    );
    // Второй отмены нет: переезд записался одной записью.
    assert!(
        !app.controller.can_undo(),
        "переезд записался несколькими записями истории"
    );
}

// Проверяем, что перетаскивание невыделенного клипа заменяет выделение и не тащит чужих.
//
// Правило то же, что у любого редактора: тянут то, что под курсором. Клип, выделенный раньше,
// остаётся на месте, иначе групповое выделение утаскивало бы чужие клипы случайно.
#[test]
fn dragging_an_unselected_clip_replaces_the_selection() {
    // Два клипа на одной дорожке: первый выделен, второй тянут.
    let (project, _track, first, second) = project_with_two_clips((0.0, 2.0), (4.0, 6.0));
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Проверяем правила шага 10: прилипание и магнит выключены.
    without_step_eleven_modes(&mut app);
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки обоих клипов идут по времени.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Выделяем первый клип кликом по нему.
    run_headless_click(&context, &mut app, chips[0].center());
    assert!(
        app.state.is_clip_selected(first),
        "первый клип не выделился"
    );
    // Тянем второй клип: он не выделен, поэтому жест ведёт только его.
    drag_from_to(
        &context,
        &mut app,
        chips[1].center(),
        Pos2::new(chips[1].center().x + 40.0, chips[1].center().y),
    );
    // Второй клип переехал, первый остался на своём месте.
    let second_start = app
        .document()
        .clip(second)
        .expect("второй клип остался")
        .start();
    assert!(second_start > secs(4.0), "второй клип не сдвинулся");
    assert_eq!(
        app.document().clip(first).map(|clip| clip.start()),
        Some(secs(0.0)),
        "выделенный ранее клип уехал вместе с чужим жестом"
    );
    // Выделение тоже заменено: главным стал клип, за который взялись.
    assert!(app.state.is_clip_selected(second));
    assert!(!app.state.is_clip_selected(first));
}

// Проверяем, что занятое место главной дорожки уводит клип на новую дорожку выше.
#[test]
fn dragging_a_clip_onto_a_neighbour_creates_an_overlay_track() {
    // Два клипа вплотную: второй начинается там, где кончается первый.
    let (project, _track, first, second) = project_with_two_clips((0.0, 2.0), (2.0, 4.0));
    // Запоминаем, сколько дорожек было до жеста.
    let tracks_before = project.tracks().len();
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Проверяем правила шага 10: прилипание и магнит выключены.
    without_step_eleven_modes(&mut app);
    // Контекст один на все кадры.
    let context = Context::default();
    // Берём плашки обоих клипов: они идут по времени.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Тянем первый клип на место второго: там нет свободного места.
    let press = chips[0].center();
    let release = Pos2::new(chips[1].center().x, chips[1].center().y);
    // Тянем клип вправо.
    drag_from_to(&context, &mut app, press, release);
    // Жест закрыт.
    assert!(!app.controller.gesture_active(), "жест остался открытым");
    // Мешающий клип остался на месте: документ его не сдвигал и не удалял.
    assert!(
        app.document().clip(second).is_some(),
        "соседний клип исчез из документа"
    );
    assert_eq!(
        app.document().clip(second).map(|clip| clip.start()),
        Some(secs(2.0)),
        "соседний клип сдвинулся без разрешения"
    );
    // Свободной дорожки не было, поэтому документ получил новую.
    assert_eq!(
        app.document().tracks().len(),
        tracks_before + 1,
        "новая дорожка под клип не появилась"
    );
    // Переехавший клип лежит на новой дорожке выше прежней.
    let track_of_moved = app
        .document()
        .track_of_clip(first)
        .expect("клип остался в документе");
    assert_ne!(
        track_of_moved.name(),
        "V1",
        "клип остался на прежней дорожке"
    );
    // Вся правка — одна запись истории: дорожка и переезд отменяются вместе.
    app.controller.undo().expect("отмена проходит");
    assert_eq!(
        app.document().tracks().len(),
        tracks_before,
        "отмена оставила созданную дорожку"
    );
    // Клип вернулся на прежнюю дорожку и на прежнее время.
    let restored = app
        .document()
        .track_of_clip(first)
        .expect("клип остался в документе");
    assert_eq!(restored.name(), "V1", "отмена не вернула клип на дорожку");
    assert!(
        !app.controller.can_undo(),
        "правка записалась несколькими записями истории"
    );
}

// Проверяем приёмку обрезки: при двойной скорости точка входа сдвигается вдвое быстрее.
#[test]
fn left_trim_at_double_speed_moves_the_source_offset_twice() {
    // Проект длиннее клипа: плашка не прилипает к кромке окна, где живёт рамка изменения размера.
    let (mut project, _track, clip) = project_with_clip((0.0, 5.0), 10.0, 40.0, 2.0);
    // Второй клип задаёт длительность проекта и уводит плашку от правой кромки окна.
    add_tail_clip(&mut project);
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    // Без магнита край едет сам, и сдвиг материала виден напрямую.
    app.state.timeline.toggle_main_magnet();
    let context = Context::default();
    // Плашка клипа: проект вписан, клип занимает всю ширину области времени.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал плашку клипа");
    // Пиксели на секунду считаются по самой плашке: она покрывает пять секунд проекта.
    let pixels_per_second = chip.width() / 5.0;
    // Нажимаем ровно на левый край: за край клип обрезают, а не перетаскивают.
    let press = Pos2::new(chip.min.x, chip.center().y);
    // Отпускаем через одну секунду таймлайна: край въезжает внутрь клипа.
    let release = Pos2::new(chip.min.x + pixels_per_second, chip.center().y);
    // Тянем левый край.
    drag_from_to(&context, &mut app, press, release);
    // Читаем клип после обрезки.
    let trimmed = app.document().clip(clip).expect("клип остался в документе");
    // Сдвиг по таймлайну получился около секунды: точность ограничена пикселями панели.
    let timeline_shift = trimmed.start().as_secs_f64() - 0.0;
    assert!(
        (timeline_shift - 1.0).abs() < 0.01,
        "левый край сдвинулся на {timeline_shift} секунды вместо одной"
    );
    // Точка входа в материал сдвинулась ровно вдвое: скорость двойная.
    let source_shift = trimmed.source_start().as_secs_f64() - 10.0;
    assert!(
        (source_shift - 2.0 * timeline_shift).abs() < 1e-6,
        "точка входа сдвинулась на {source_shift} вместо удвоенного сдвига"
    );
    // Длина клипа уменьшилась на тот же сдвиг: правый край не двигался.
    assert!(
        (trimmed.duration().as_secs_f64() - (5.0 - timeline_shift)).abs() < 0.01,
        "длина клипа изменилась не так, как сдвинулся левый край"
    );
}

// Проверяем приоритет края: нажатие у края обрезает клип, а не двигает его.
#[test]
fn grabbing_the_edge_trims_instead_of_moving() {
    // Проект длиннее клипа: плашка не прилипает к кромке окна, где живёт рамка изменения размера.
    let (mut project, _track, clip) = project_with_clip((0.0, 4.0), 0.0, 10.0, 1.0);
    // Второй клип задаёт длительность проекта и уводит плашку от правой кромки окна.
    add_tail_clip(&mut project);
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Проверяем правила шага 10: прилипание и магнит выключены.
    without_step_eleven_modes(&mut app);
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашка клипа: берём левую, второй клип стоит правее.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал плашку клипа");
    // Пиксели на секунду считаются по плашке: клип покрывает четыре секунды проекта.
    let pixels_per_second = chip.width() / 4.0;
    // Нажимаем у правого края и тянем влево на секунду.
    let press = Pos2::new(chip.max.x - 1.0, chip.center().y);
    let release = Pos2::new(chip.max.x - 1.0 - pixels_per_second, chip.center().y);
    // Тянем край.
    drag_from_to(&context, &mut app, press, release);
    // Читаем клип после жеста.
    let trimmed = app.document().clip(clip).expect("клип остался в документе");
    // Начало клипа не сдвинулось: двигали край, а не тело.
    assert_eq!(
        trimmed.start(),
        secs(0.0),
        "клип переехал вместо обрезки края"
    );
    // Длина стала меньше примерно на секунду.
    let duration = trimmed.duration().as_secs_f64();
    assert!(
        (duration - 3.0).abs() < 0.05,
        "правый край обрезался не на секунду: длина {duration}"
    );
}

// Проверяем, что обрезка за границу материала ничего не меняет и не пишет историю.
#[test]
fn trim_past_the_source_changes_nothing() {
    // Клип забирает из источника ровно столько, сколько в нём есть.
    let (project, _track, clip) = project_with_clip((0.0, 2.0), 0.0, 2.0, 1.0);
    // Запоминаем документ до жеста: он должен остаться прежним.
    let before = project.clone();
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашка клипа.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал плашку клипа");
    // Пиксели на секунду считаются по плашке: клип покрывает две секунды проекта.
    let pixels_per_second = chip.width() / 2.0;
    // Тянем правый край за конец материала.
    let press = Pos2::new(chip.max.x - 1.0, chip.center().y);
    let release = Pos2::new(chip.max.x - 1.0 + pixels_per_second, chip.center().y);
    drag_from_to(&context, &mut app, press, release);
    // Материала нет: документ остался прежним.
    assert_eq!(
        app.document().clip(clip).map(|clip| clip.duration()),
        Some(secs(2.0)),
        "клип вышел за конец материала"
    );
    // Отказ не оставил записи истории.
    assert!(
        !app.controller.can_undo(),
        "неудавшаяся обрезка записала историю"
    );
    // Документ совпадает с исходным: частичных правок не осталось.
    assert_eq!(app.document(), &before, "отказ оставил частичные правки");
}

// Проверяем, что Escape отменяет жест и не оставляет записи истории.
#[test]
fn escape_cancels_a_clip_drag_without_history() {
    // Документ с одним клипом.
    let (project, _track, clip) = project_with_clip((0.0, 4.0), 0.0, 4.0, 1.0);
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    // Свободный перенос: магнит сам решал бы, где стоять единственному клипу.
    app.state.timeline.toggle_main_magnet();
    let context = Context::default();
    // Плашка клипа.
    let chip = video_chips(&context, &mut app)
        .into_iter()
        .next()
        .expect("кадр нарисовал плашку клипа");
    // Начинаем перетаскивание и уводим курсор вправо.
    let press = chip.center();
    let moved = Pos2::new(chip.max.x + 40.0, chip.center().y);
    drag_steps(&context, &mut app, press, moved);
    // Клип уже переехал: предпросмотр показывает живое изменение.
    assert!(
        app.document().clip(clip).map(|clip| clip.start()) > Some(secs(0.0)),
        "живой предпросмотр не дошёл до документа"
    );
    // Escape отменяет жест до отпускания кнопки.
    run_frame(
        &context,
        &mut app,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        1.1,
    );
    // Жест закрыт отменой.
    assert!(!app.controller.gesture_active(), "Escape не закрыл жест");
    // Клип вернулся на прежнее место.
    assert_eq!(
        app.document().clip(clip).map(|clip| clip.start()),
        Some(secs(0.0)),
        "отмена жеста не вернула клип"
    );
    // Отпускание кнопки после отмены ничего не записывает.
    run_frame(&context, &mut app, pointer_events(moved, false), 1.2);
    assert!(
        !app.controller.can_undo(),
        "отменённый жест записал историю"
    );
}

// Проверяем рамку выделения: она выделяет задетые клипы и снимает выделение по пустому месту.
#[test]
fn marquee_selects_the_touched_clips_and_empty_click_clears_it() {
    // Первый клип в начале, второй — в конце: между ними есть пустое место.
    let (project, _track, first, second) = project_with_two_clips((0.0, 1.0), (5.0, 6.0));
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Плашки обоих клипов.
    let chips = video_chips(&context, &mut app);
    assert_eq!(chips.len(), 2, "кадр нарисовал не две плашки: {chips:?}");
    // Рамку начинаем в пустом месте между клипами и тянем вправо, задевая второй клип.
    let gap_x = (chips[0].max.x + chips[1].min.x) / 2.0;
    let press = Pos2::new(gap_x, chips[0].center().y);
    let release = Pos2::new(chips[1].center().x, chips[1].center().y);
    // Растягиваем рамку.
    drag_from_to(&context, &mut app, press, release);
    // Выделен ровно тот клип, которого коснулась рамка.
    assert_eq!(
        app.state.primary_clip(),
        Some(second),
        "рамка выделила не тот клип"
    );
    assert!(
        !app.state.is_clip_selected(first),
        "рамка задела клип, который стоит вне её"
    );
    // Клик по пустому месту снимает выделение.
    run_headless_click(&context, &mut app, Pos2::new(gap_x, chips[0].center().y));
    assert!(
        app.state.primary_clip().is_none(),
        "клик по пустому месту не снял выделение"
    );
    // Документ от выделения не меняется: это состояние интерфейса, а не файла проекта.
    assert!(app.document().clip(first).is_some());
}

// Проверяем скраббинг: плейхед идёт за курсором, а воспроизведение встаёт на паузу по настройке.
#[test]
fn scrubbing_the_ruler_moves_the_playhead_and_pauses_playback() {
    // Документ из двух клипов: длительность проекта положительна, между клипами есть пауза.
    let (project, _track, _first, _second) = project_with_two_clips((0.0, 1.0), (5.0, 6.0));
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Полоса линейки нужна для точек скраббинга.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Горизонтальные границы линейки и её середина по вертикали.
    let (left, right, middle) = ruler_band(&shapes, &app.config).expect("кадр нарисовал линейку");
    // Включаем воспроизведение: скраббинг должен его остановить.
    app.apply_transport_action(crate::state::player::TransportAction::TogglePlayback);
    // Ведём плейхед по линейке от четверти её ширины к трём четвертям.
    let press = Pos2::new(left + (right - left) * 0.25, middle);
    let release = Pos2::new(left + (right - left) * 0.75, middle);
    // Скраббинг — это перетаскивание: плейхед идёт за курсором, пока кнопка нажата.
    run_frame(&context, &mut app, pointer_events(press, true), 1.0);
    // Первый кадр движения начинает скраббинг.
    let mid = Pos2::new((press.x + release.x) / 2.0, middle);
    run_frame(&context, &mut app, vec![Event::PointerMoved(mid)], 1.01);
    let after_mid = app.state.player.playhead();
    assert!(
        after_mid > secs(0.0),
        "скраббинг не сдвинул плейхед: {after_mid:?}"
    );
    // Воспроизведение остановлено: мышь и часы плеера не спорят за плейхед.
    assert!(
        !app.state.player.is_playing(),
        "скраббинг не остановил воспроизведение"
    );
    // Ведём курсор дальше: плейхед следует за ним, а не ждёт отпускания.
    run_frame(&context, &mut app, vec![Event::PointerMoved(release)], 1.02);
    let after_drag = app.state.player.playhead();
    assert!(
        after_drag > after_mid,
        "плейхед не пошёл за курсором: {after_mid:?} → {after_drag:?}"
    );
    // Отпускание ничего не отменяет: плейхед остаётся на последнем месте.
    run_frame(&context, &mut app, pointer_events(release, false), 1.03);
    assert_eq!(
        app.state.player.playhead(),
        after_drag,
        "отпускание сдвинуло плейхед прочь от курсора"
    );
    // Документ от скраббинга не меняется: плейхед — состояние интерфейса.
    assert_eq!(app.document().clip_count(), 2);
}

// Проверяем, что выключенная настройка паузы оставляет воспроизведение идущим.
#[test]
fn scrubbing_keeps_playing_when_the_pause_setting_is_off() {
    // Документ из двух клипов: длительность проекта положительна.
    let (project, _track, _first, _second) = project_with_two_clips((0.0, 1.0), (5.0, 6.0));
    // Собираем приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Выключаем паузу при скраббинге так же, как это делает переключатель режимов.
    app.workspace.apply(
        crate::workspace::WorkspaceAction::SetPauseOnScrub(false),
        &context,
        &app.config.layout,
    );
    // Полоса линейки нужна для точек скраббинга.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Горизонтальные границы линейки и её середина по вертикали.
    let (left, right, middle) = ruler_band(&shapes, &app.config).expect("кадр нарисовал линейку");
    // Включаем воспроизведение и тянем плейхед по линейке.
    app.apply_transport_action(crate::state::player::TransportAction::TogglePlayback);
    let press = Pos2::new(left + (right - left) * 0.25, middle);
    let release = Pos2::new(left + (right - left) * 0.5, middle);
    run_frame(&context, &mut app, pointer_events(press, true), 1.0);
    run_frame(&context, &mut app, vec![Event::PointerMoved(release)], 1.01);
    // Воспроизведение продолжается: настройка выключена.
    assert!(
        app.state.player.is_playing(),
        "выключенная настройка всё равно поставила паузу"
    );
    // Плейхед всё равно встал туда, куда его повели.
    assert!(app.state.player.playhead() > secs(0.0));
}

/// Быстрый щелчок с Ctrl: пока окно рисует кадр, мышь и клавиша уже отпущены. Клип всё равно добавляется
/// к выделению, а не заменяет его.
#[test]
fn a_quick_ctrl_click_adds_to_the_selection() {
    let (project, _track, first, second) = project_with_two_clips((0.0, 2.0), (4.0, 6.0));
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let context = Context::default();
    let chips = video_chips(&context, &mut app);
    run_headless_click(&context, &mut app, chips[0].center());
    let at = chips[1].center();
    let held = Modifiers::CTRL | Modifiers::COMMAND;
    run_frame(&context, &mut app, vec![Event::PointerMoved(at)], 1.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: held,
    };
    let quick = vec![
        Event::ModifiersChanged(held),
        button(true),
        button(false),
        Event::ModifiersChanged(Modifiers::NONE),
    ];
    run_frame(&context, &mut app, quick, 1.1);
    run_frame(&context, &mut app, Vec::new(), 1.2);
    assert!(app.state.is_clip_selected(second), "второй добавлен");
    assert!(
        app.state.is_clip_selected(first),
        "первый остался выделенным"
    );
}

/// Щелчок по линейке у самого конца монтажа ставит курсор в конец, а не за кадр до него.
#[test]
fn a_click_on_the_ruler_next_to_the_end_lands_on_the_end() {
    let (project, _, _) = project_with_clip((0.0, 4.0), 0.0, 4.0, 1.0);
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    let context = Context::default();
    let chip = video_chips(&context, &mut app)[0];
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.1)).shapes;
    let (_, _, middle) = ruler_band(&shapes, &app.config).unwrap();
    let near = Pos2::new(chip.right() - 2.0, middle);
    run_frame(&context, &mut app, pointer_events(near, true), 0.2);
    run_frame(&context, &mut app, pointer_events(near, false), 0.3);
    run_frame(&context, &mut app, Vec::new(), 0.4);
    assert_eq!(app.state.player.playhead(), secs(4.0));
}
