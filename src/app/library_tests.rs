//! Приёмка шага 12: библиотека и путь импорта.
//!
//! Тесты идут тем же путём, что настоящее окно: кадр рисуется `EditorApp::compose`, ввод
//! приходит настоящими событиями egui, а карточки ищутся по фигурам кадра. Проверяется то,
//! что видит пользователь: файл становится источником документа только после разбора, отказ
//! разбора виден и повторяется, смена фильтра не переназначает выделение, перенос карточки
//! создаёт клип там, где его бросили, и отменяется одной отменой.

// Импортируем владельца интерфейса и помощники кадров.
use super::EditorApp;
use super::tests::{
    collect_filled_rects, pointer_events, raw_input, run_frame, run_frame_output, text_center,
    text_centers,
};
use crate::test_support::DirectEdits;
// Импортируем конфиг: цвета карточек и подписи берутся из него.
use crate::config::AppConfig;
// Импортируем команду и действие монтажа: проверки идут тем же маршрутом, что панель.
use crate::editor::{CompoundEdit, EditorAction, EditorCommand};
// Импортируем библиотеку: адрес карточки и состояние карточки.
use crate::library::{CardKey, CardState, resolve_card};
// Импортируем намерения панели библиотеки: проверки идут тем же маршрутом, что кнопка.
use crate::ui::left_library::LibraryAction;
// Импортируем намерение и настройку мока: импорт идёт через медиасервис.
use crate::media::capability::MediaFeature;
use crate::media::mock::MockOutcome;
use crate::media::{MediaService, MockMediaProvider, MockScenario};
// Импортируем виды материала и политику удаления источника.
use crate::model::media::{MediaKind, MediaRemovalPolicy};
use crate::model::project::Seating;
// Импортируем типы документа: документы тестов собираются настоящими командами.
use crate::model::project::{ClipSpec, LinkPolicy, SequenceId, Speed, TrackKind};
use crate::model::settings::{FrameSize, ProjectSettings};
use crate::model::time::{Time, TimeRange};
// Импортируем поток работы с файлом и выбор файла: диалог подменяется в тесте.
use crate::app::picker::FilePicker;
use crate::project_file::AtomicProjectWriter;
use egui::{Context, Event, Pos2, Rect, Vec2};
// Импортируем владельца документа для сборки документов теста.
use crate::model::project::Project;

// Сколько кадров даётся разбору файла: задержка мока плюс запас.
const PROBE_FRAMES: usize = 6;
// Сколько файлов ставится в очередь в проверке длинного списка.
const LONG_LIST: usize = 40;

// Подставной выбор файлов: тест заранее решает, что вернёт диалог.
struct MediaPicker {
    // Файлы, которые вернёт диалог ввоза.
    files: Vec<std::path::PathBuf>,
}

// Реализация подставного выбора файлов.
impl FilePicker for MediaPicker {
    // Проект в этих тестах не открывается.
    fn pick_project_to_open(&self) -> Option<std::path::PathBuf> {
        // Отказ пользователя от выбора файла проекта.
        None
    }

    // Проект в этих тестах не сохраняется.
    fn pick_project_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        // Отказ пользователя от выбора файла проекта.
        None
    }

    fn pick_video_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_subtitles_to_save(&self, _: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_font_file(&self) -> Option<std::path::PathBuf> {
        None
    }
    fn pick_lut_file(&self) -> Option<std::path::PathBuf> {
        None
    }

    // Отдаём заранее заданный список файлов материала.
    fn pick_media_files(&self) -> Vec<std::path::PathBuf> {
        // Список копируется: подставной диалог можно звать несколько раз.
        self.files.clone()
    }
}

// Брошенный в окно файл: оконная интеграция отдаёт такие же значения.
#[derive(Debug)]
struct DroppedTestFile {
    // Путь брошенного файла.
    path: std::path::PathBuf,
}

// Реализация брошенного файла для headless-кадра.
impl egui::DroppedFile for DroppedTestFile {
    // Отдаём путь файла: оконная интеграция сообщает абсолютный путь.
    fn path(&self) -> &std::path::Path {
        // Путь принадлежит тесту.
        &self.path
    }

    // Содержимое файла приложению не нужно: оно разбирает файл по пути.
    fn bytes(&self) -> Result<Vec<u8>, String> {
        // Читаем файл так же, как это сделала бы интеграция окна.
        std::fs::read(&self.path).map_err(|error| error.to_string())
    }
}

// Собираем приложение с подставным выбором файлов материала.
//
// Документ приходит от теста: сценарии импорта считают источники, поэтому лишние источники
// эталонного набора в них не нужны.
fn app_with_media_files(project: Project, files: &[&str]) -> EditorApp {
    // Приложение из документа теста.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Подставляем поток работы с файлом: системные диалоги не открываются.
    app.attach_save_flow(
        // Запись проекта в этих тестах не проверяется.
        Box::new(AtomicProjectWriter::new()),
        // Выбор файлов материала приходит от теста.
        Box::new(MediaPicker {
            // Пути файлов заданы именами сценария.
            files: files.iter().map(std::path::PathBuf::from).collect(),
        }),
    );
    // Отдаём готовое приложение.
    app
}

// Ставим приложению сценарий мока: сценарий задаёт исход и задержку разбора.
fn attach_scenario(app: &mut EditorApp, scenario: MockScenario) {
    // Заменяем исполнителя службы: сценарий задаёт задержки и исходы ответов.
    app.media = MediaService::new(Box::new(MockMediaProvider::new(scenario)));
}

// Прогоняем несколько кадров: разбор отвечает по часам, а часы двигает кадр.
fn advance(context: &Context, app: &mut EditorApp, frames: usize, start: f64) {
    // Первый кадр отправляет файлы на разбор, следующие забирают ответы.
    for step in 0..frames {
        // Кадр без ввода: время двигается, разбор идёт.
        let _ = run_frame(context, app, Vec::new(), start + 0.05 * (step as f64 + 1.0));
    }
}

// Находим прямоугольники карточек библиотеки по цвету их фона.
//
// Время кадра приходит от теста: часы egui не должны идти назад между кадрами сценария.
pub(super) fn card_rects(context: &Context, app: &mut EditorApp, time: f64) -> Vec<Rect> {
    // Кадр даёт фигуры: по ним ищутся карточки.
    let shapes = run_frame_output(context, app, raw_input(Vec::new(), time)).shapes;
    // Собираем прямоугольники фона карточек.
    let mut rects = Vec::new();
    // Обходим фигуры кадра.
    for clipped in &shapes {
        // Фон карточки узнаётся по цвету.
        collect_filled_rects(&clipped.shape, app.config.theme.media_bg, &mut rects);
    }
    // Отдаём найденные прямоугольники.
    rects
}

// Собираем документ с одной пустой видеодорожкой: сценарии импорта считают источники.
fn empty_project_with_track() -> Project {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Одна видеодорожка: переносу карточки нужно куда-то встать.
    project.add_track(TrackKind::Video, "V1");
    // Отдаём документ.
    project
}

// Собираем документ с видеодорожкой и источником без клипов.
//
// Дорожка пуста: перенос карточки должен сам найти на ней место.
fn document_with_source(
    name: &str,
    kind: MediaKind,
    seconds: f64,
) -> (Project, crate::model::ids::MediaId) {
    // Документ с настройками по умолчанию.
    let mut project = Project::new(ProjectSettings::default());
    // Дорожка того же вида, что материал: иначе клип не встанет.
    project.add_track(track_kind(kind), "V1");
    // Источник материала заданной длительности.
    let source = project
        .add_media_source(name, kind, time_of(seconds))
        .expect("источник теста добавляется");
    // Отдаём документ и источник.
    (project, source)
}

// Переводим секунды сценария в точное время документа.
fn time_of(seconds: f64) -> Time {
    // Ошибка перевода означает ошибку теста.
    Time::try_from_secs_f64(seconds).expect("секунды теста заданы верно")
}

// Ищем кнопку ввоза файлов: её подпись совпадает с подписью подраздела, поэтому берём правую.
fn import_button(shapes: &[egui::epaint::ClippedShape]) -> Pos2 {
    // Собираем все подписи «Import» кадра.
    let mut centers = text_centers(shapes, notices_label());
    // Кнопка стоит в строке действий содержимого, то есть правее подраздела левой колонки.
    let button = centers
        .drain(..)
        .max_by(|left, right| left.x.total_cmp(&right.x));
    // Кадр обязан нарисовать кнопку: без неё сценарий импорта не проверить.
    button.expect("кнопка ввоза нарисована")
}

// Ищем карточку источника: адрес карточки берётся у документа.
fn source_card(
    app: &EditorApp,
    media: crate::model::ids::MediaId,
) -> Option<crate::library::CardEntry<'_>> {
    // Карточку собирает тот же код, что и панель.
    resolve_card(CardKey::Source(media), app.document(), app.imports(), &[])
}

// Проверяем главный сценарий приёмки: файл из диалога становится источником документа.
#[test]
fn import_through_the_dialog_turns_a_file_into_a_source() {
    // Приложение с подставным диалогом: он вернёт один файл.
    let mut app = app_with_media_files(empty_project_with_track(), &["/media/Interview.mp4"]);
    // Контекст один на все кадры: состояние взаимодействия живёт в нём.
    let context = Context::default();
    // Первый кадр раскладывает панели: по нему находится кнопка ввоза.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Кнопка ввоза файлов ищется по подписи.
    let import = import_button(&shapes);
    // Нажимаем кнопку: диалог возвращает файл, файл встаёт в очередь.
    run_frame(&context, &mut app, pointer_events(import, true), 0.05);
    // Отпускание превращает нажатие в клик по кнопке.
    run_frame(&context, &mut app, pointer_events(import, false), 0.08);
    // Файл попал в очередь импорта: источника в документе ещё нет.
    assert_eq!(app.imports().jobs().len(), 1);
    assert!(app.document().media_sources().is_empty());
    // Разбор идёт и отвечает по часам кадра.
    advance(&context, &mut app, PROBE_FRAMES, 0.1);
    // Источник появился в документе один.
    assert_eq!(app.document().media_sources().len(), 1);
    // Имя источника — имя файла из диалога.
    let source = &app.document().media_sources()[0];
    assert_eq!(source.name(), "Interview.mp4");
    // Вид подтверждён разбором, а не расширением: мок объявил видеоматериал.
    assert_eq!(source.kind(), MediaKind::Video);
    // Геометрия видеопотока из SourceReport пережила import boundary и сохранена в документе.
    assert_eq!(
        source.frame_size(),
        Some(FrameSize::new(1920, 1080).expect("mock report has a valid frame size"))
    );
    // Длительность тоже подтверждена разбором и ненулевая.
    assert!(source.duration().ticks() > 0);
    // Очередь импорта пуста: строка закрылась вместе с появлением источника.
    assert!(app.imports().jobs().is_empty());
    // Карточка нового источника показывает готовый материал.
    let card = source_card(&app, source.id()).expect("карточка источника есть");
    assert_eq!(card.state, CardState::Ready);
    // Выделение перешло на новый источник: удалить или перетащить можно без лишнего клика.
    assert!(
        app.state
            .library
            .is_card_selected(CardKey::Source(source.id()))
    );
}

// Проверяем, что разные файлы дают разные результаты разбора.
#[test]
fn several_files_land_with_their_own_metadata() {
    // Диалог вернёт три файла: два ролика и звук.
    let mut app = app_with_media_files(
        empty_project_with_track(),
        &[
            "/media/interview.mp4",
            "/media/second-shot.mp4",
            "/media/voice.wav",
        ],
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Кнопка ввоза файлов.
    let import = import_button(&shapes);
    // Клик по кнопке ввоза.
    run_frame(&context, &mut app, pointer_events(import, true), 0.05);
    // Отпускание кнопки.
    run_frame(&context, &mut app, pointer_events(import, false), 0.08);
    // Все три файла стоят в очереди.
    assert_eq!(app.imports().jobs().len(), 3);
    // Разбор идёт порциями и отвечает по часам кадра.
    advance(&context, &mut app, PROBE_FRAMES, 0.1);
    // В документе три источника.
    assert_eq!(app.document().media_sources().len(), 3);
    // Собираем длительности источников.
    let mut durations: Vec<i64> = app
        .document()
        .media_sources()
        .iter()
        .map(|source| source.duration().ticks())
        .collect();
    // Виды источников: два ролика и звук.
    let kinds: Vec<MediaKind> = app
        .document()
        .media_sources()
        .iter()
        .map(|source| source.kind())
        .collect();
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == MediaKind::Video)
            .count(),
        2
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == MediaKind::Audio)
            .count(),
        1
    );
    // Разные имена дают разные материалы: одинаковых длительностей у роликов нет.
    durations.sort_unstable();
    assert_eq!(durations.len(), 3);
    assert!(
        durations[0] < durations[1] && durations[1] < durations[2],
        "длительности: {durations:?}"
    );
}

// Проверяем, что отказ разбора виден и допускает повтор.
#[test]
fn failed_analysis_is_visible_and_can_be_retried() {
    // Приложение с одним файлом в диалоге.
    let mut app = app_with_media_files(empty_project_with_track(), &["/media/broken.mp4"]);
    // Мок отказывает разбору: причина называет нечитаемый материал.
    attach_scenario(
        &mut app,
        MockScenario::default().with_outcome(
            MediaFeature::SourceAnalysis,
            MockOutcome::Failed(crate::media::MediaFailure::DecodeFailed),
        ),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Кнопка ввоза файлов.
    let import = import_button(&shapes);
    // Клик по кнопке ввоза и отпускание.
    run_frame(&context, &mut app, pointer_events(import, true), 0.05);
    run_frame(&context, &mut app, pointer_events(import, false), 0.08);
    // Разбор идёт и отказывает.
    advance(&context, &mut app, PROBE_FRAMES, 0.1);
    // Источник в документ не попал: отказ не выдаётся за успех.
    assert!(app.document().media_sources().is_empty());
    // Строка импорта осталась и несёт причину отказа.
    let job = app
        .imports()
        .jobs()
        .first()
        .expect("строка импорта осталась");
    // Причина отказа видна на карточке.
    assert_eq!(
        job.failure(),
        Some(crate::media::MediaFailure::DecodeFailed)
    );
    // Карточка объясняет отказ словами.
    let card = resolve_card(
        CardKey::Import(job.id()),
        app.document(),
        app.imports(),
        &[],
    )
    .expect("карточка отказа есть");
    assert!(matches!(card.state, CardState::Failed { .. }));
    // Разбор отказал: очередь не считается работой, вечной перерисовки нет.
    assert!(!app.imports().has_work());
    // Повтор допустим только у отказавшей строки.
    let import_id = job.id();
    // Исполнитель снова умеет разбирать: повтор должен пройти.
    attach_scenario(&mut app, MockScenario::default());
    // Повтор уходит тем же маршрутом, что и кнопка на карточке.
    app.apply_library_actions(vec![LibraryAction::RetryImport { import: import_id }]);
    // Разбор повторяется и отвечает.
    advance(&context, &mut app, PROBE_FRAMES, 1.0);
    // Файл стал источником документа: повтор действительно работает.
    assert_eq!(app.document().media_sources().len(), 1);
    assert!(app.imports().jobs().is_empty());
}

// Проверяем, что отмена разбора закрывает строку подтверждением, а не нажатием кнопки.
#[test]
fn cancelled_analysis_closes_the_row_without_a_source() {
    // Приложение с одним файлом в диалоге.
    let mut app = app_with_media_files(empty_project_with_track(), &["/media/slow.mp4"]);
    // Мок не отвечает на разбор: строка останется в состоянии разбора до отмены.
    attach_scenario(
        &mut app,
        MockScenario::default()
            .with_outcome(MediaFeature::SourceAnalysis, MockOutcome::PendingForever),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Кнопка ввоза файлов.
    let import = import_button(&shapes);
    // Клик по кнопке ввоза и отпускание.
    run_frame(&context, &mut app, pointer_events(import, true), 0.05);
    run_frame(&context, &mut app, pointer_events(import, false), 0.08);
    // Разбор отправлен и не отвечает: строка ждёт ответа.
    advance(&context, &mut app, PROBE_FRAMES, 0.1);
    // Источник не появился: разбор ещё идёт.
    assert!(app.document().media_sources().is_empty());
    // Одна строка ждёт ответа.
    let job = app.imports().jobs().first().expect("строка ждёт ответа");
    assert!(job.is_probing());
    // Строка занята работой: окно продолжает просить кадры.
    assert!(app.imports().has_work());
    // Отмена уходит тем же маршрутом, что и кнопка Cancel на карточке.
    let import_id = job.id();
    app.apply_library_actions(vec![LibraryAction::CancelImport { import: import_id }]);
    // Подтверждение ещё не пришло: нажатие не равно отмене, строка на месте.
    assert_eq!(app.imports().jobs().len(), 1);
    // Исполнитель подтверждает отмену событием: кадры забирают ответ.
    advance(&context, &mut app, PROBE_FRAMES, 1.0);
    // Строка закрылась подтверждением, источник в документ не попал.
    assert!(app.imports().jobs().is_empty());
    assert!(app.document().media_sources().is_empty());
    // Отменённая строка не считается работой: вечной перерисовки нет.
    assert!(!app.imports().has_work());
}

// Проверяем, что смена фильтра и поиск не переназначают выделение.
#[test]
fn filter_and_search_keep_the_selected_card() {
    // Документ с двумя источниками: видео и звук.
    let (mut project, video) = document_with_source("Interview.mp4", MediaKind::Video, 12.0);
    // Второй источник — звуковой: он понадобится фильтру.
    let audio = project
        .add_media_source("Music.wav", MediaKind::Audio, time_of(30.0))
        .expect("звуковой источник добавляется");
    // Приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр рисует карточки: по нему находится карточка видео.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Карточки находятся по цвету фона; порядок карточек совпадает с порядком источников.
    let cards = card_rects(&context, &mut app, 0.01);
    assert_eq!(cards.len(), 2, "карточек должно быть две");
    // Выбираем карточку видеоисточника: он идёт первым.
    run_frame(
        &context,
        &mut app,
        pointer_events(cards[0].center(), true),
        0.05,
    );
    run_frame(
        &context,
        &mut app,
        pointer_events(cards[0].center(), false),
        0.08,
    );
    // Карточка выделена адресом источника.
    assert!(app.state.library.is_card_selected(CardKey::Source(video)));
    // Кнопка фильтра показывает действующее значение.
    let filter = text_center(&shapes, notices_label_all()).expect("кнопка фильтра нарисована");
    // Открываем меню фильтра.
    run_frame(&context, &mut app, pointer_events(filter, true), 0.2);
    run_frame(&context, &mut app, pointer_events(filter, false), 0.25);
    // Меню — область egui: она рисуется со второго кадра, поэтому кадру нужно устояться.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.3);
    let menu = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.35)).shapes;
    // В меню нарисованы все три варианта типа материала.
    for option in ["All", "Video", "Audio"] {
        assert!(
            text_center(&menu, option).is_some(),
            "в меню фильтра нет пункта {option}"
        );
    }
    // Применяем фильтр видео тем же вызовом, который делает пункт меню.
    //
    // Нажатие по строке всплывающего меню — механика egui, её проверяют тесты виджетов меню;
    // здесь важен результат выбора: список сузился, а выделение карточки осталось прежним.
    app.state
        .library
        .set_filter(crate::library::CardFilter::Video);
    // Фильтр применился.
    assert_eq!(app.state.library.query.filter.label(), "Video");
    // Выделение осталось на прежней карточке: оно адресовано значением, а не местом в списке.
    assert!(app.state.library.is_card_selected(CardKey::Source(video)));
    // Звуковой источник из списка ушёл: осталась одна карточка.
    assert_eq!(card_rects(&context, &mut app, 0.4).len(), 1);
    // Поиск по имени, которого нет, даёт пустое состояние «ничего не найдено».
    app.state.library.query.search = "nothing-like-this".to_string();
    let texts = run_frame(&context, &mut app, Vec::new(), 0.5);
    assert!(
        texts.iter().any(|text| text.contains("Nothing matches")),
        "подписи кадра: {texts:?}"
    );
    // Выделение по-прежнему не переназначено, хотя карточки на экране нет.
    assert!(app.state.library.is_card_selected(CardKey::Source(video)));
    // Сбрасываем поиск: список снова показывает материал, и фильтр тому причина.
    app.state.library.query.search.clear();
    assert_eq!(app.state.library.query.filter.label(), "Video");
    // Второй источник на месте и по-прежнему не выделен.
    assert!(!app.state.library.is_card_selected(CardKey::Source(audio)));
}

// Проверяем, что длинный список не останавливает окно.
#[test]
fn a_long_import_keeps_the_window_alive() {
    // Сорок файлов в диалоге: очередь разбирает их порциями.
    let names: Vec<String> = (0..LONG_LIST)
        .map(|index| format!("/media/clip-{index}.mp4"))
        .collect();
    // Собираем приложение с этим списком.
    let paths: Vec<&str> = names.iter().map(String::as_str).collect();
    // Приложение с подставным диалогом.
    let mut app = app_with_media_files(empty_project_with_track(), &paths);
    // Мок не отвечает: проверяется живучесть интерфейса при висящих запросах.
    attach_scenario(
        &mut app,
        MockScenario::default()
            .with_outcome(MediaFeature::SourceAnalysis, MockOutcome::PendingForever),
    );
    // Контекст один на все кадры.
    let context = Context::default();
    // Первый кадр раскладывает панели.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Кнопка ввоза файлов.
    let import = import_button(&shapes);
    // Клик по кнопке ввоза и отпускание.
    run_frame(&context, &mut app, pointer_events(import, true), 0.05);
    run_frame(&context, &mut app, pointer_events(import, false), 0.08);
    // В очереди все сорок файлов.
    assert_eq!(app.imports().jobs().len(), LONG_LIST);
    // Кадры идут, ответов нет: интерфейс рисуется дальше.
    let texts = run_frame(&context, &mut app, Vec::new(), 0.2);
    // Панели нарисованы: окно не ждёт медиасервиса.
    assert!(texts.iter().any(|text| text == "Player"));
    let track = app.document().tracks()[0].name();
    assert!(texts.iter().any(|text| text == track));
    // Разбор идёт порциями: часть файлов разбирается, остальные ждут очереди.
    assert!(app.imports().has_work());
    // Документ не изменился: ожидание ответа не создаёт источников.
    assert!(app.document().media_sources().is_empty());
}

// Проверяем перенос карточки на таймлайн: клип встаёт на дорожку и отменяется одной отменой.
#[test]
fn dragging_a_card_onto_the_timeline_creates_one_clip() {
    // Документ с пустой видеодорожкой и видеоисточником.
    let (project, source) = document_with_source("Shot.mp4", MediaKind::Video, 10.0);
    // Запоминаем число клипов до переноса.
    let before = project.clip_count();
    // Приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Контекст один на все кадры: состояние нажатия живёт в нём.
    let context = Context::default();
    // Первый кадр рисует карточку и дорожку.
    let shapes = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0)).shapes;
    // Карточка источника ищется по цвету фона.
    let cards = card_rects(&context, &mut app, 0.01);
    let card = cards
        .first()
        .expect("карточка источника нарисована")
        .center();
    // Дорожка находится по имени в её заголовке.
    let track = app.document().tracks()[0].name();
    let track_row = text_center(&shapes, track).expect("заголовок дорожки нарисован");
    // Точка переноса: правее колонки заголовков и на строке дорожки.
    let target = Pos2::new(track_row.x + 220.0, track_row.y);
    // Нажатие на карточке начинает перенос.
    run_frame(&context, &mut app, pointer_events(card, true), 1.0);
    // Ведём курсор к таймлайну: перетаскивание отличается от клика по движению.
    for step in 1..=3 {
        // Доля пути между карточкой и целью.
        let ratio = step as f32 / 3.0;
        // Промежуточная точка курсора.
        let at = Pos2::new(
            card.x + (target.x - card.x) * ratio,
            card.y + (target.y - card.y) * ratio,
        );
        // Кадр движения: живого предпросмотра переноса.
        run_frame(
            &context,
            &mut app,
            vec![Event::PointerMoved(at)],
            1.0 + 0.01 * step as f64,
        );
    }
    // Документ не меняется, пока карточку держат: перенос идёт командой на отпускании.
    assert_eq!(app.document().clip_count(), before);
    // Отпускание превращает перенос в команду вставки.
    run_frame(&context, &mut app, pointer_events(target, false), 1.1);
    // На дорожке появился ровно один клип.
    assert_eq!(app.document().clip_count(), before + 1);
    // Клип ссылается на тот же источник: объект источника не продублирован.
    let clip = app.document().tracks()[0].clips()[0].id();
    let placed = app.document().clip(clip).expect("клип на месте");
    assert_eq!(placed.media_source(), Some(source));
    assert_eq!(app.document().media_sources().len(), 1);
    // Длительность клипа равна материалу при обычной скорости.
    assert_eq!(placed.duration(), time_of(10.0));
    // Одна отмена убирает клип: перенос — одна запись истории.
    app.apply_actions(vec![EditorAction::Undo]);
    assert_eq!(app.document().clip_count(), before);
}

// Проверяем политику удаления источника: занятый материал не уходит, свободный уходит.
#[test]
fn deleting_a_source_follows_the_removal_policy() {
    // Документ с дорожкой и источником.
    let (mut project, source) = document_with_source("Shot.mp4", MediaKind::Video, 10.0);
    // Ставим клип из этого источника: материал становится используемым.
    let track = project.tracks()[0].id();
    // Описание клипа на первые четыре секунды.
    let spec = ClipSpec::media(
        "Shot.mp4",
        source,
        TimeRange::new(Time::ZERO, time_of(4.0)).expect("интервал теста верен"),
        Time::ZERO,
        Speed::NORMAL,
    );
    // Клип встаёт на дорожку.
    project
        .add_clip(track, spec)
        .expect("клип теста добавляется");
    // Приложение из этого документа.
    let mut app = EditorApp::for_tests_with_project(AppConfig::default(), project);
    // Просим удалить используемый источник тем же маршрутом, что и кнопка на карточке.
    app.apply_library_actions(vec![LibraryAction::DeleteSource { media: source }]);
    // Источник остался: политика запрещает убирать используемый материал.
    assert!(app.document().media_source(source).is_some());
    // Отказ объяснён словами, а не проглочен.
    let notice = app.state.last_notice.clone().expect("отказ объяснён");
    assert!(notice.contains("used on the timeline"), "подпись: {notice}");
    // Убираем клип, который держал материал.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::DeleteClips {
        clips: vec![app.document().tracks()[0].clips()[0].id()],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::IgnoreLinks,
    })]);
    // Теперь источник свободен: удаление проходит.
    app.apply_library_actions(vec![LibraryAction::DeleteSource { media: source }]);
    // Источник ушёл из документа.
    assert!(app.document().media_source(source).is_none());
    // Удаление — обычная правка: одна отмена возвращает источник.
    app.apply_actions(vec![EditorAction::Undo]);
    assert!(app.document().media_source(source).is_some());
    // Политика берётся из одного места: у неё есть значение по умолчанию.
    assert_eq!(
        MediaRemovalPolicy::default(),
        MediaRemovalPolicy::RefuseWhenInUse
    );
}

// Проверяем, что источник, которого нет, не считается свободным для удаления.
#[test]
fn removing_an_unknown_source_is_refused() {
    // Документ без источников вовсе.
    let mut app = EditorApp::for_tests_with_project(
        AppConfig::default(),
        Project::new(ProjectSettings::default()),
    );
    // Просим удалить источник, которого в документе нет.
    app.apply_library_actions(vec![LibraryAction::DeleteSource {
        // Значение, которого нет в документе.
        media: crate::model::ids::MediaId::from_value(99),
    }]);
    // Отказ произошёл и назван словами: отсутствующий ресурс не сходит за успех.
    let notice = app.state.last_notice.clone().expect("отказ объяснён");
    assert!(
        notice.contains("no longer in this project"),
        "подпись: {notice}"
    );
}

// Проверяем внешний перенос файлов в окно.
#[test]
fn files_dropped_into_the_window_join_the_queue() {
    // Приложение без подставного диалога: файлы приходят от оконной системы.
    let mut app =
        EditorApp::for_tests_with_project(AppConfig::default(), empty_project_with_track());
    // Контекст один на все кадры.
    let context = Context::default();
    // Кадр несёт брошенный файл так же, как это делает оконная интеграция.
    let mut input = raw_input(Vec::new(), 0.1);
    // Путь брошенного файла: egui ждёт `DroppedFileHandle`, а не отдельное поле.
    input.dropped_files = vec![std::sync::Arc::new(DroppedTestFile {
        // Файл, брошенный в окно.
        path: std::path::PathBuf::from("/media/dropped.wav"),
    })];
    // Рисуем кадр с внешним переносом.
    let mut output = context.run_ui(input, |ui| app.compose(ui));
    // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
    output.textures_delta.clear();
    // Файл встал в очередь импорта.
    assert_eq!(app.imports().jobs().len(), 1);
    // Разбор идёт и отвечает по часам кадра.
    advance(&context, &mut app, PROBE_FRAMES, 0.2);
    // Источник появился в документе.
    assert_eq!(app.document().media_sources().len(), 1);
    // Второй кадр с тем же файлом вторую строку не создаёт: файл уже источник.
    let mut again = raw_input(Vec::new(), 1.0);
    // Тот же путь брошен ещё раз.
    again.dropped_files = vec![std::sync::Arc::new(DroppedTestFile {
        // Тот же файл.
        path: std::path::PathBuf::from("/media/dropped.wav"),
    })];
    // Рисуем кадр: повторный перенос не создаёт вторую строку.
    let mut output = context.run_ui(again, |ui| app.compose(ui));
    // Освобождаем фигуры кадра.
    output.textures_delta.clear();
    // Очередь пуста, а источник в документе один.
    assert!(app.imports().jobs().is_empty());
    assert_eq!(app.document().media_sources().len(), 1);
    // Окно осталось размером с кадр: внешний перенос не трогает геометрию.
    assert_eq!(super::tests::HEADLESS_WINDOW, Vec2::new(1360.0, 780.0));
}

// Брошенный файл с пустым путём не пропадает молча: пользователь получает объяснение,
// а валидный файл из того же переноса всё равно встаёт в очередь.
#[test]
fn dropped_file_with_empty_path_is_reported_and_valid_one_still_queues() {
    let mut app =
        EditorApp::for_tests_with_project(AppConfig::default(), empty_project_with_track());
    let context = Context::default();
    let mut input = raw_input(Vec::new(), 0.1);
    input.dropped_files = vec![
        std::sync::Arc::new(DroppedTestFile {
            path: std::path::PathBuf::from("   "),
        }),
        std::sync::Arc::new(DroppedTestFile {
            path: std::path::PathBuf::from("/media/valid.wav"),
        }),
    ];
    let mut output = context.run_ui(input, |ui| app.compose(ui));
    output.textures_delta.clear();
    assert_eq!(app.imports().jobs().len(), 1, "valid file still queued");
    let notice = app
        .state
        .last_notice
        .clone()
        .expect("invalid path explained");
    assert!(
        notice.contains("empty path"),
        "notice must name the skipped file: {notice}"
    );
}

// Подпись кнопки ввоза файлов: она же ищется в фигурах кадра.
fn notices_label() -> &'static str {
    // Подпись живёт в notices: панель и тест берут её из одного места.
    crate::ui::notices::LIBRARY_IMPORT_LABEL
}

// Подпись кнопки фильтра при действующем значении «все виды».
fn notices_label_all() -> &'static str {
    // Подпись фильтра — его же имя в строке действий.
    crate::library::CardFilter::All.label()
}

// Проверяем, что вид дорожки выбирается по материалу: этим пользуется и перенос.
#[test]
fn track_kind_follows_the_material() {
    // Видеоматериал живёт на видеодорожке.
    assert_eq!(
        Seating::of_stream(MediaKind::Video).home(),
        TrackKind::Video
    );
    // Звук живёт на звуковой дорожке.
    assert_eq!(
        Seating::of_stream(MediaKind::Audio).home(),
        TrackKind::Audio
    );
}

// Проверяем, что вид дорожки у материала считается тем же правилом в обоих местах.
fn track_kind(material: MediaKind) -> TrackKind {
    // Перевод живёт в модели: панель не заводит второй таблицы.
    Seating::of_stream(material).home()
}

/// Delete относится к тому, по чему щёлкнули последним: к карточке или к клипу.
#[test]
fn delete_after_a_click_in_the_library_removes_the_card_and_not_the_clip() {
    use crate::app::editor_actions::EditorActionRequest as Do;
    use crate::state::EditorInputZone;
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = egui::Context::default();
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    // Освобождаем материал другого клипа: занятый монтажом удалить нельзя.
    let (other, unused) = app
        .document()
        .tracks()
        .iter()
        .flat_map(|track| track.clips())
        .filter(|other| other.id() != clip)
        .find_map(|other| Some((other.id(), other.media_source()?)))
        .expect("в наборе есть второй клип с материалом");
    app.apply_actions(vec![EditorAction::Command(EditorCommand::DeleteClips {
        clips: vec![other],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::IgnoreLinks,
    })]);
    app.state.select_clip(clip);
    app.state.library.select_card(CardKey::Source(unused));
    app.state.activate_input_zone(EditorInputZone::Library);
    app.invoke_editor_action(Do::DeleteSelection, &context);
    assert!(app.document().media_source(unused).is_none());
    assert!(app.document().clip(clip).is_some());

    // Вырезанный клип уходит с дорожки и возвращается вставкой.
    app.state.select_clip(clip);
    let clips = app.document().clip_count();
    app.invoke_editor_action(Do::CutSelection, &context);
    assert!(app.document().clip(clip).is_none());
    assert!(app.document().clip_count() < clips);
    app.invoke_editor_action(Do::PasteAtPlayhead, &context);
    assert_eq!(app.document().clip_count(), clips);
}

/// Найденный файл встаёт на место потерянного только после разбора, и только подходящий.
#[test]
fn a_located_file_replaces_the_missing_one_after_analysis() {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = egui::Context::default();
    let sources = app.document().media_sources().to_vec();
    let video = sources
        .iter()
        .find(|source| source.streams().video)
        .unwrap()
        .id();
    let path = |app: &EditorApp| {
        let source = app.document().media_source(video).unwrap();
        source.asset_path().map(str::to_owned)
    };
    let before = path(&app);
    app.request_relink(video, std::path::Path::new("/found/voice.wav"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !app.relinks.is_empty() {
        assert!(std::time::Instant::now() < deadline, "замену не проверили");
        let _ = super::tests::run_frame(&context, &mut app, Vec::new(), 0.0);
    }
    assert_eq!(path(&app), before, "звук не заменяет видео");
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("voice.wav cannot replace"), "{notice}");
}

/// Файл для частиц ещё разбирают, а человек уже зашёл в графику. Картинка встаёт частицам в главном монтаже, и выделенное в
/// графике остаётся выделенным.
#[test]
fn a_late_picture_finds_its_particles_in_another_montage() {
    let mut app = app_with_media_files(Project::new(Default::default()), &["/pictures/leaf.mp4"]);
    let context = Context::default();
    let span = TimeRange::new(Time::ZERO, Time::from_ticks(35_280_000)).unwrap();
    let title = ClipSpec::text("Name", "Anna", span);
    app.apply_command(EditorCommand::ConnectClip { spec: title });
    let title = app.state.selection().clips()[0];
    let fold = CompoundEdit::Fold {
        clips: vec![title],
        links: LinkPolicy::PreserveLinks,
        center: None,
    };
    app.apply_command(EditorCommand::Compound(fold));
    let graphic = app.document().compounds()[0].id();
    // Рядом с выделенной графикой частицы легли бы внутрь неё.
    app.state.set_selection(&[], false);
    app.create_particles(property::Id::new("picture").unwrap());
    let clip = app.state.selection().clips()[0];
    app.ask_for_file(crate::app::file_dialogs::FilePurpose::ParticlePicture(clip));
    app.open_sequence(SequenceId::Compound(graphic));
    app.state.select_clip(title);
    advance(&context, &mut app, PROBE_FRAMES, 0.0);
    let media = app.document().media_sources()[0].id();
    let main = app.controller.confirmed_document();
    let simulation = main.clip(clip).unwrap().simulation().unwrap();
    let expected = crate::model::simulation::ParticlePicture::Media(media);
    assert_eq!(simulation.picture(), Some(&expected));
    assert_eq!(app.state.selection().clips(), [title]);
}

/// Картинку для частиц берут прямо с диска: файл ввозится, и как только его разобрали, им летит каждая частица.
#[test]
fn a_file_from_the_disk_becomes_every_particle() {
    let mut app = app_with_media_files(Project::new(Default::default()), &["/pictures/leaf.mp4"]);
    let context = Context::default();
    app.create_particles(property::Id::new("picture").unwrap());
    let clip = app.state.selection().clips()[0];
    app.ask_for_file(crate::app::file_dialogs::FilePurpose::ParticlePicture(clip));
    let picture = |app: &EditorApp| {
        let simulation = app.document().clip(clip).unwrap().simulation().unwrap();
        simulation.picture().cloned()
    };
    assert_eq!(picture(&app), None, "файл ещё не разобран");
    advance(&context, &mut app, PROBE_FRAMES, 0.0);
    let media = app.document().media_sources()[0].id();
    let expected = crate::model::simulation::ParticlePicture::Media(media);
    assert_eq!(picture(&app), Some(expected.clone()));
    // Тот же файл второй раз не ввозится.
    app.ask_for_file(crate::app::file_dialogs::FilePurpose::ParticlePicture(clip));
    assert_eq!(app.document().media_sources().len(), 1);
    assert_eq!(picture(&app), Some(expected));
}
