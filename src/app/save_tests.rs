//! Тесты работы с файлом проекта на уровне приложения.
//! Тесты идут путём пользователя: пункт меню → поток файла → фоновая запись → документ.
//! Системный диалог выбора файла не открывается: путь подставляет подставной выбор,
//! а сам диалог остаётся ручной проверкой в настоящем окне.

// Импортируем работу с файлами: тесты проверяют, что запись действительно произошла.
use crate::test_support::DirectEdits;
use std::fs;
// Импортируем путь файла проекта.
use std::path::PathBuf;
// Импортируем счётчик: подставной выбор файла отвечает по-разному на первый и второй вопрос.
use std::sync::atomic::{AtomicUsize, Ordering};
// Импортируем системное время: подставная запись сообщает своё время.
use std::time::{Duration, SystemTime};

// Импортируем egui-типы: кадр рисуется без окна, а закрытие окна приходит событием.
use egui::{Context, ViewportCommand, ViewportId};

// Импортируем всё из родительского модуля приложения.
use super::*;
// Импортируем подставной выбор файла: системный диалог в тестах не открывается.
use crate::app::picker::FilePicker;
// Импортируем решения потока работы с файлом.
use crate::saving::Autosaving;
use crate::session::project::{FileChoice, PendingIntent};
// Импортируем команду монтажа: правка документа идёт тем же путём, что и из панели.
use crate::editor::EditorCommand;
// Импортируем состояние сохранности: тесты проверяют его словами пользователя.
use crate::editor::SaveState;
// Импортируем точное время для маркера правки.
use crate::model::time::Time;
// Импортируем настоящую запись, чтение файла и исполнителя записи.
use crate::project_file::{AtomicProjectWriter, Grounds, ProjectWriter, load_document};
// Импортируем общие средства тестов: временный каталог, подставные записи и документ с путём.
use crate::test_support::{FakeWriter, FlakyWriter, TempDir, project_with_asset_path};

// Импортируем помощники кадра: они уже умеют рисовать кадр без окна и нажимать на контролы.
use super::tests::{raw_input, run_frame, run_frame_output, run_headless_click, text_center};

// Сколько раз тест ждёт ответа фоновой записи: шаг ожидания — миллисекунда.
const SAVE_WAIT_STEPS: usize = 2_000;

// Путь старого проекта через меню открытия, отрисовку и Save As под новым брендом.
mod any_life;
mod asked;
mod asleep;
mod branding;
mod close;
mod consent;
mod doubts;
mod every_fault;
mod fallen;
mod foreign;
mod identity;
mod in_turn;
mod kept_view;
mod killed;
mod last_copy;
mod left_over;
mod mid_gesture;
mod numbers;
mod offered;
mod opening;
mod promised;
mod really_saved;
mod recent;
mod safety;
mod silent_disk;
mod unread;
mod unseen;
mod variants;
mod while_typing;

// Подставной выбор файла: тест заранее решает, какой путь вернёт диалог.
struct ScriptedPicker {
    // Путь, который вернёт выбор существующего проекта.
    open: Option<PathBuf>,
    // Путь, который вернёт выбор места сохранения.
    save: Option<PathBuf>,
    // Сколько раз спрашивали путь сохранения.
    save_calls: AtomicUsize,
    // Файлы материала, которые вернёт выбор импорта.
    media: Vec<PathBuf>,
}

/// Диалог, в котором человек выберет это место для проекта.
pub(in crate::app) fn saves_as(place: PathBuf) -> Box<dyn FilePicker> {
    Box::new(ScriptedPicker {
        open: None,
        save: Some(place),
        save_calls: AtomicUsize::new(0),
        media: Vec::new(),
    })
}

// Реализация подставного выбора файла.
impl FilePicker for ScriptedPicker {
    // Отдаём заранее заданный путь открытия.
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        // `None` означает отказ пользователя от выбора файла.
        self.open.clone()
    }

    // Отдаём заранее заданный путь сохранения только в первый раз.
    fn pick_project_to_save(&self, _: &std::path::Path) -> Option<PathBuf> {
        // Повторный вопрос о пути означает ошибку: у проекта уже есть файл.
        if self.save_calls.fetch_add(1, Ordering::Relaxed) == 0 {
            // Первый вопрос получает заранее заданный путь.
            return self.save.clone();
        }
        // Дальше подставной пользователь отказывается выбирать файл.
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
    fn pick_media_files(&self) -> Vec<PathBuf> {
        // Пустой список означает закрытый диалог.
        self.media.clone()
    }
}

// Собираем приложение с подставным выбором файла и заданным исполнителем записи.
pub(super) fn app_with_files(
    // Путь, который вернёт выбор открытия.
    open: Option<PathBuf>,
    // Путь, который вернёт выбор сохранения.
    save: Option<PathBuf>,
    // Исполнитель записи: настоящий файл или подставной.
    writer: Box<dyn ProjectWriter>,
) -> EditorApp {
    // Собираем приложение с набором данных по умолчанию.
    let mut app = EditorApp::for_tests(AppConfig::default());
    // Подставляем поток работы с файлом: системные диалоги не открываются.
    app.attach_save_flow(
        writer,
        Box::new(ScriptedPicker {
            open,
            save,
            save_calls: AtomicUsize::new(0),
            media: Vec::new(),
        }),
    );
    // Отдаём готовое приложение.
    app
}

// Добавляем маркер: это настоящая правка документа, меняющая содержимое файла.
fn edit_document(
    // Приложение, документ которого правится.
    app: &mut EditorApp,
    // Время маркера в секундах.
    at_seconds: f64,
) {
    // Правим документ тем же маршрутом, что и панель.
    app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker {
        // Точное время маркера.
        at: Time::try_from_secs_f64(at_seconds).expect("время теста должно быть числом"),
    })]);
}

// Дожидаемся ответа диска: пишут и читают проект свои потоки, независимо от кадров теста.
fn wait_for_save(app: &mut EditorApp) {
    // Отсутствие ответа — ошибка теста, а не рабочее состояние.
    assert!(
        settles(app),
        "фоновая запись не завершилась за отведённое время"
    );
}

/// То же, а не дождались — решает тот, кто спросил.
fn settles(app: &mut EditorApp) -> bool {
    // Ждём ограниченное время: вечно висящий поток означает ошибку теста.
    for _ in 0..SAVE_WAIT_STEPS {
        // У свободного писаря рассказано уже всё, и ближайший кадр это разберёт.
        let was_writing = app.save.is_writing() || app.save.opening().is_some();
        // Ответ применяется на кадре: так же это делает настоящее окно.
        app.pump_save();
        // Записи больше нет: ответ получен. Сам кадр мог начать следующую.
        let is_writing = app.save.is_writing()
            || app.save.is_checking()
            || app.save.opening().is_some()
            || app.controller.save_in_progress();
        if !was_writing && !is_writing && !app.controller.is_counting() {
            return true;
        }
        // Даём потоку время на запись файла.
        std::thread::sleep(Duration::from_millis(1));
    }
    false
}

impl EditorApp {
    /// Дожидается, пока открываемый проект прочитают и он встанет на место нынешнего. Не открывают ничего — не ждёт.
    pub(super) fn wait_for_opening(&mut self) {
        for _ in 0..SAVE_WAIT_STEPS {
            self.pump_save();
            if self.save.opening().is_none() && !self.save.is_checking() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("проект так и не прочитали");
    }

    /// Ждёт от окна дела, которому сперва надо заглянуть в файл проекта: взгляд кончается на кадре.
    pub(super) fn pump_until(&mut self, what: &str, is_so: impl Fn(&mut Self) -> bool) {
        for _ in 0..SAVE_WAIT_STEPS {
            self.pump_save();
            if is_so(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("так и нет: {what}");
    }

    /// Просит открыть проект и дожидается, пока за него возьмутся.
    pub(super) fn begins_opening(&mut self) {
        self.apply_file_choice(FileMenuChoice::Open);
        self.pump_until("открывают", |app| app.save.opening().is_some());
    }
}

// Проверяем главный сценарий приёмки: сохранение и открытие возвращают тот же документ.
#[test]
fn save_and_open_restore_the_document() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("save-open");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью: выбор открытия и сохранения указывает на этот файл.
    let mut app = app_with_files(
        // Открытие вернёт тот же путь.
        Some(path.clone()),
        // Сохранение вернёт тот же путь.
        Some(path.clone()),
        // Настоящая атомарная запись.
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ: у проекта появится содержимое, отличное от исходного.
    edit_document(&mut app, 1.0);
    // Запоминаем документ, который должен уехать в файл.
    let written = app.document().clone();
    // Первое сохранение неизвестного проекта спрашивает имя файла.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Документ совпадает с файлом.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    // Путь проекта теперь известен.
    assert_eq!(app.save_flow().location(), Some(path.as_path()));
    // Файл действительно лежит на диске.
    assert!(path.is_file());
    // Вносим ещё одну правку: она в файл не попадала.
    edit_document(&mut app, 2.0);
    // Документ отличается от файла.
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    // Открытие при несохранённых правках сначала спрашивает пользователя.
    app.apply_file_choice(FileMenuChoice::Open);
    // Вопрос задан, документ при этом не менялся.
    assert_eq!(app.save_flow().question(), Some(PendingIntent::OpenProject));
    // Пользователь отказывается от правок.
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    app.wait_for_opening();
    // Документ вернулся к содержимому файла: второй правки в нём нет.
    // Пустую дорожку демо-набора открытие убирает.
    let mut expected = written;
    expected.remove_all_empty_tracks();
    assert_eq!(app.document(), &expected);
    // Файл содержит документ, поэтому состояние снова «сохранён».
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}

// Проверяем, что отказ записи виден состоянием и не теряет правки.
#[test]
fn write_failure_marks_save_failed() {
    // Готовим путь, по которому подставная запись «не сможет» писать.
    let path = PathBuf::from("/fasticreator-tests/denied.fcreator");
    // Собираем приложение с подставным отказом записи.
    let mut app = app_with_files(
        // Открытие в этом тесте не нужно.
        None,
        // Сохранение идёт по заданному пути.
        Some(path.clone()),
        // Подставная запись отказывает по причине доступа.
        Box::new(FakeWriter::failing(std::io::ErrorKind::PermissionDenied)),
    );
    // Правим документ: сохранять есть что.
    edit_document(&mut app, 1.0);
    // Сохраняем документ.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся ответа записи.
    wait_for_save(&mut app);
    // Состояние говорит об отказе, а не притворяется сохранённым файлом.
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    // Времени сохранения нет: успешной записи не было.
    assert_eq!(app.controller.saved_at(), None);
    // Правка осталась в документе.
    assert_eq!(app.document().markers().len(), 1);
}

/// Первая запись ещё не названного проекта сорвалась. Файл человек уже выбрал: второй раз о нём не спрашивают, запись идёт туда
/// же.
#[test]
fn a_failed_first_write_is_repeated_into_the_chosen_file() {
    let directory = TempDir::new("first-write-again");
    let path = directory.file("later/project.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(load_document(&path).unwrap().document, *app.document());
    assert_eq!(app.save.location(), Some(&*path));
}

// Проверяем, что просьба сохранить во время идущей записи дожидается её, а второй раз то же самое не пишут.
#[test]
fn a_second_save_waits_for_the_first() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("second-save");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью.
    let mut app = app_with_files(
        Some(path.clone()),
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Запускаем первую запись.
    app.apply_file_choice(FileMenuChoice::Save);
    // Запись идёт: владелец документа ещё не получил ответа.
    assert!(app.controller.save_in_progress());
    // Вторая просьба сохранить поверх первой не начинается.
    app.apply_file_choice(FileMenuChoice::Save);
    assert!(app.controller.save_in_progress());
    // Дожидаемся окончания записи.
    wait_for_save(&mut app);
    // Документ записан, и сказано это один раз и без отказов.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    assert_eq!(app.state.last_notice.as_deref(), Some("Project saved."));
}

// Проверяем, что правка во время записи не становится сохранённой.
#[test]
fn edits_during_write_stay_dirty() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("edits-during-write");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью.
    let mut app = app_with_files(
        Some(path.clone()),
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Запускаем запись снимка с одним маркером.
    app.apply_file_choice(FileMenuChoice::Save);
    // Пока запись идёт, документ успевает измениться.
    edit_document(&mut app, 2.0);
    // Дожидаемся ответа записи: он относится к прежнему снимку.
    wait_for_save(&mut app);
    // Документ новее записанного снимка: состояние честно говорит о правках.
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    // В файле лежит именно записанный снимок: в нём один маркер.
    let loaded = load_document(&path).expect("файл должен читаться");
    assert_eq!(loaded.document.markers().len(), 1);
    // В живом документе маркеров два.
    assert_eq!(app.document().markers().len(), 2);
}

// Проверяем, что время сохранения приходит от успешной записи, а не от часов кадра.
#[test]
fn saved_time_comes_from_the_write() {
    // Задаём заведомо отличимое время успешной записи.
    let written_at = SystemTime::UNIX_EPOCH + Duration::from_secs(4_242);
    // Готовим путь файла проекта.
    let path = PathBuf::from("/fasticreator-tests/stamp.fcreator");
    // Собираем приложение с подставной записью, сообщающей своё время.
    let mut app = app_with_files(
        // Открытие в этом тесте не нужно.
        None,
        // Сохранение идёт по заданному пути.
        Some(path),
        // Подставная запись сообщает известное время.
        Box::new(FakeWriter::reporting(written_at)),
    );
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Прогоняем кадры с большим временем: часы отрисовки к сохранению отношения не имеют.
    let context = Context::default();
    // Первый кадр показывает проект в работе.
    let _ = run_frame(&context, &mut app, Vec::new(), 0.0);
    // Сохраняем документ.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся ответа записи.
    wait_for_save(&mut app);
    // Время сохранения — ровно то, что сообщила запись.
    assert_eq!(app.controller.saved_at(), Some(written_at));
}

// Проверяем, что повреждённый файл не подменяет документ.
#[test]
fn corrupted_file_leaves_the_document_untouched() {
    // Готовим временный каталог и повреждённый файл проекта.
    let directory = TempDir::new("corrupted");
    // Путь файла проекта.
    let path = directory.file("broken.fcreator");
    // Пишем текст, который не является файлом проекта.
    fs::write(&path, b"{ this is not a project").expect("файл должен записываться");
    // Собираем приложение: выбор открытия указывает на повреждённый файл.
    let mut app = app_with_files(Some(path), None, Box::new(AtomicProjectWriter::new()));
    // Запоминаем документ до попытки открытия.
    let before = app.document().clone();
    // Пробуем открыть повреждённый файл.
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    // Документ остался прежним: частично разобранный файл документом не становится.
    assert_eq!(app.document(), &before);
    // Служебная полоса объясняет отказ словами.
    let notice = app.state.last_notice.clone().unwrap_or_default();
    // Подпись называет путь и причину.
    assert!(notice.starts_with("Could not open"), "получено: {notice}");
}

// Проверяем, что источник без доступного файла не выбрасывается из проекта.
#[test]
fn unavailable_source_is_reported_on_open() {
    // Готовим временный каталог, файл материала и файл проекта.
    let directory = TempDir::new("offline");
    // Путь файла материала.
    let media = directory.file("clip.mp4");
    // Создаём файл материала.
    fs::write(&media, b"synthetic").expect("файл материала должен создаваться");
    // Собираем документ со ссылкой на этот файл.
    let project = project_with_asset_path(media.to_str().expect("путь теста должен быть строкой"));
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Сохраняем документ в файл.
    crate::project_file::save_document(&project, &path, &AtomicProjectWriter)
        .expect("документ должен сохраняться");
    // Файл материала исчезает.
    fs::remove_file(&media).expect("файл материала должен удаляться");
    // Собираем приложение: выбор открытия указывает на файл проекта.
    let mut app = app_with_files(Some(path), None, Box::new(AtomicProjectWriter::new()));
    // Открываем проект.
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    // Источник остался в документе: недоступность файла не повод его выбрасывать.
    assert_eq!(app.document().media_sources().len(), 1);
    // Служебная полоса говорит о недоступном файле.
    let notice = app.state.last_notice.clone().unwrap_or_default();
    // Подпись называет число недоступных источников.
    assert!(
        notice.contains("1 source file is unavailable"),
        "получено: {notice}"
    );
    // Поток файла помнит недоступные источники: библиотека отметит их на шаге 12.
    assert_eq!(app.save_flow().unresolved_sources().len(), 1);
}

// Проверяем, что New при несохранённых правках сначала спрашивает пользователя.
#[test]
fn new_project_waits_for_the_answer() {
    // Готовим приложение без выбора файла: диалог в этом тесте не нужен.
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Запоминаем документ до вопроса.
    let before = app.document().clone();
    // Просим новый проект.
    app.apply_file_choice(FileMenuChoice::New);
    // Вопрос задан.
    assert_eq!(app.save_flow().question(), Some(PendingIntent::NewProject));
    // Документ не изменился: решение принимает пользователь.
    assert_eq!(app.document(), &before);
    // Пользователь отказывается от действия.
    app.apply_unsaved_answer(UnsavedAnswer::Cancel);
    // Вопрос снят, документ прежний.
    assert_eq!(app.save_flow().question(), None);
    assert_eq!(app.document(), &before);
    // Просим новый проект ещё раз.
    app.apply_file_choice(FileMenuChoice::New);
    // Пользователь соглашается потерять правки.
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    // Документ заменён пустым проектом.
    assert_eq!(app.document().clip_count(), 0);
    assert_eq!(app.document().markers().len(), 0);
    // Файла у нового проекта нет.
    assert_eq!(app.save_flow().location(), None);
    // Проект ещё не записывали.
    assert_eq!(app.controller.save_state(), SaveState::NeverSaved);
}

// Проверяем, что при согласии сохранить документ сначала пишется, а потом выполняется действие.
#[test]
fn saving_before_new_project_writes_the_file() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("save-before-new");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью.
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ: сохранять есть что.
    edit_document(&mut app, 1.0);
    // Запоминаем документ, который должен уехать в файл.
    let written = app.document().clone();
    // Просим новый проект: правки сначала требуют ответа.
    app.apply_file_choice(FileMenuChoice::New);
    // Пользователь соглашается сначала сохранить.
    app.apply_unsaved_answer(UnsavedAnswer::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Файл содержит прежний документ.
    let loaded = load_document(&path).expect("файл должен читаться");
    assert_eq!(loaded.document, written);
    // Действие выполнено: живёт новый пустой проект.
    assert_eq!(app.document().clip_count(), 0);
    // Вопрос снят.
    assert_eq!(app.save_flow().question(), None);
}

// Проверяем, что включённое автоматическое сохранение действительно пишет документ.
#[test]
fn autosave_really_writes_the_document() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("autosave");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью.
    let mut app = app_with_files(
        Some(path.clone()),
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Сохраняем проект первый раз: у него появляется путь.
    edit_document(&mut app, 1.0);
    // Сохранение выбирает путь заново: проект ещё не сохраняли.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Включаем автоматическое сохранение: интервал отсчитывается от этого времени.
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    // Переключатель включён.
    assert!(app.save_flow().autosave_enabled());
    // Правим документ после включения.
    edit_document(&mut app, 2.0);
    // Документ отличается от файла.
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    // Интервал истекает: автосохранение срабатывает.
    app.save_flow().time_is_up();
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Файл содержит свежий документ вместе со второй правкой.
    let loaded = load_document(&path).expect("файл должен читаться");
    assert_eq!(loaded.document, *app.document());
    // Два маркера действительно доехали до файла.
    assert_eq!(loaded.document.markers().len(), 2);
    // Документ совпадает с файлом.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}

// Проверяем, что закрытие окна при несохранённых правках сначала требует ответа.
#[test]
fn close_waits_for_the_answer() {
    // Готовим приложение без выбора файла: закрытию он не нужен.
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    // Правим документ: закрывать окно с потерями нельзя.
    edit_document(&mut app, 1.0);
    // Готовим кадр с просьбой закрыть окно от системы.
    let context = Context::default();
    // Первый кадр: просьба закрытия приходит событием окна.
    let output = close_from_system(&context, &mut app, 0.0);
    // Закрытие отменено: приложение сначала спрашивает пользователя.
    assert!(!app.close_is_confirmed());
    // Окно закрывать не разрешено.
    assert!(!viewport_commands(&output).contains(&ViewportCommand::Close));
    // Вопрос задан.
    assert_eq!(app.save_flow().question(), Some(PendingIntent::CloseWindow));
    // Пользователь соглашается потерять правки.
    app.apply_unsaved_answer(UnsavedAnswer::Discard);
    // Следующий кадр закрывает окно: разрешение выдал поток файла.
    let final_output = close::wait_for_close(&context, &mut app, 0.1);
    // Приложение просит закрыть окно.
    assert!(viewport_commands(&final_output).contains(&ViewportCommand::Close));
}

// Проверяем, что чистое окно закрывается без вопросов.
#[test]
fn clean_close_does_not_ask() {
    // Готовим приложение без правок.
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    // Кадр с просьбой закрыть окно.
    let context = Context::default();
    // Приложение не спрашивает: терять нечего.
    let output = close_from_system(&context, &mut app, 0.0);
    // Вопроса нет.
    assert_eq!(app.save_flow().question(), None);
    // Приложение просит закрыть окно.
    let final_output = if viewport_commands(&output).contains(&ViewportCommand::Close) {
        output
    } else {
        close::wait_for_close(&context, &mut app, 0.1)
    };
    assert!(viewport_commands(&final_output).contains(&ViewportCommand::Close));
}

// Просьба закрыть окно от системы и кадр после неё: просьбу принимают раньше кадра.
fn close_from_system(context: &Context, app: &mut EditorApp, time: f64) -> egui::FullOutput {
    app.request_close();
    run_frame_output(context, app, raw_input(Vec::new(), time))
}

// Собираем команды, которые приложение отправило окну за кадр.
fn viewport_commands(
    // Кадр интерфейса.
    output: &egui::FullOutput,
) -> Vec<ViewportCommand> {
    // Команды окна лежат в выводе кадра по идентификатору окна.
    output
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

// Проверяем путь пользователя: кнопка File открывает меню, а пункт Save пишет проект.
#[test]
fn file_menu_saves_the_project_through_the_ui() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("menu-save");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью: сохранение выберет этот путь.
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ: сохранять есть что.
    edit_document(&mut app, 1.0);
    // Контекст переиспользуется: без него egui потеряет состояние нажатия.
    let context = Context::default();
    // Первый кадр: находим кнопку меню по её подписи.
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Кнопка меню стоит в шапке окна.
    let file_button = text_center(&output.shapes, "File").expect("шапка рисует кнопку меню File");
    // Нажимаем кнопку: меню открывается.
    run_headless_click(&context, &mut app, file_button);
    // Кадр с открытым меню: находим пункт сохранения.
    let menu_output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.1));
    // Пункт сохранения нарисован в открытом меню.
    let save_row =
        text_center(&menu_output.shapes, "Save").expect("открытое меню рисует пункт Save");
    // Нажимаем пункт: путь выбирает подставной выбор файла.
    run_headless_click(&context, &mut app, save_row);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Файл записан по выбранному пути.
    assert!(path.is_file());
    // Документ совпадает с файлом.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}

// Проверяем путь пользователя: подтверждение действительно исполняется кнопкой окна.
#[test]
fn unsaved_dialog_discards_through_the_ui() {
    // Готовим приложение без выбора файла: подтверждению он не нужен.
    let mut app = app_with_files(None, None, Box::new(AtomicProjectWriter::new()));
    // Правим документ: закрывать проект с потерями нельзя.
    edit_document(&mut app, 1.0);
    // Просим новый проект: при несохранённых правках это вопрос к пользователю.
    app.apply_file_choice(FileMenuChoice::New);
    // Контекст переиспользуется: без него egui потеряет состояние нажатия.
    let context = Context::default();
    // Первый кадр с вопросом: окно egui первый кадр только измеряет.
    let _ = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    // Второй кадр рисует подтверждение целиком: находим кнопку отказа от правок.
    let output = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.05));
    // Кнопка отказа рисуется модальным окном.
    let discard = text_center(&output.shapes, "Don't Save")
        .expect("подтверждение рисует кнопку отказа от правок");
    // Нажимаем кнопку подтверждения.
    run_headless_click(&context, &mut app, discard);
    // Действие выполнено: живёт новый пустой проект.
    assert_eq!(app.document().clip_count(), 0);
    // Вопрос снят.
    assert_eq!(app.save_flow().question(), None);
    // Следующий кадр больше не рисует подтверждение.
    let after = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.1));
    // Подписи кнопки отказа в кадре нет.
    assert!(text_center(&after.shapes, "Don't Save").is_none());
}

// Проверяем, что сохранение по известному пути не спрашивает имя файла повторно.
#[test]
fn save_to_known_path_does_not_ask_again() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("known-path");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с настоящей записью: путь выбирается только один раз.
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Первое сохранение спрашивает путь: проекта ещё не сохраняли.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Файл проекта появился.
    assert!(path.is_file());
    // Вносим ещё одну правку.
    edit_document(&mut app, 2.0);
    // Сохранение идёт по известному пути: выбор файла больше не спрашивают.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Документ снова совпадает с файлом.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    // В файле лежат обе правки.
    let loaded = load_document(&path).expect("файл должен читаться");
    assert_eq!(loaded.document.markers().len(), 2);
}

// Проверяем, что шапка показывает имя открытого файла, а не прежнее название.
#[test]
fn project_name_follows_the_file() {
    // Готовим временный каталог и путь файла проекта с понятным именем.
    let directory = TempDir::new("title");
    // Путь файла проекта.
    let path = directory.file("My Clip.fcreator");
    // Собираем приложение с настоящей записью.
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    // До сохранения шапка показывает название по умолчанию.
    assert_eq!(app.state.project_name, "Untitled");
    // Правим документ и сохраняем его под выбранным именем файла.
    edit_document(&mut app, 1.0);
    // Сохранение спрашивает путь и записывает файл.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Шапка показывает имя файла без расширения.
    assert_eq!(app.state.project_name, "My Clip");
    // Новый проект возвращает название по умолчанию.
    app.apply_file_choice(FileMenuChoice::New);
    wait_for_save(&mut app);
    // Проект сохранён, правок нет: новый проект создаётся без вопроса.
    assert_eq!(app.state.project_name, "Untitled");
}

// Проверяем, что автосохранение повторяет неудачную запись: работа не теряется.
#[test]
fn autosave_retries_a_failed_save() {
    // Готовим временный каталог и путь файла проекта.
    let directory = TempDir::new("autosave-retry");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем приложение с записью, которая отказывает ровно один раз.
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(FlakyWriter::failing_once()),
    );
    // Правим документ.
    edit_document(&mut app, 1.0);
    // Первое сохранение отказывает.
    app.apply_file_choice(FileMenuChoice::Save);
    // Дожидаемся ответа записи.
    wait_for_save(&mut app);
    // Состояние говорит об отказе, но путь проекта уже известен.
    assert_eq!(app.controller.save_state(), SaveState::SaveFailed);
    // Включаем автоматическое сохранение.
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    // Интервал истекает: автосохранение повторяет запись.
    app.save_flow().time_is_up();
    // Дожидаемся записи.
    wait_for_save(&mut app);
    // Документ записан: неудача не осталась последним словом.
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    // Файл создан.
    assert!(path.is_file());
    // Файл содержит документ вместе с правкой.
    let loaded = load_document(&path).expect("файл должен читаться");
    assert_eq!(loaded.document.markers().len(), 1);
}

/// Срок автосохранения выбирает человек: выбор действует сразу и переживает перезапуск.
#[test]
fn the_autosave_period_is_chosen_by_the_person() {
    let directory = TempDir::new("autosave-period");
    let path = directory.file("project.fcreator");
    let mut app = app_with_files(None, Some(path), Box::new(AtomicProjectWriter::new()));
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let chosen = |seconds| Autosaving {
        is_on: true,
        every: std::time::Duration::from_secs(seconds),
    };
    app.change_settings(|own| own.autosave_seconds = 600);
    assert_eq!(app.workspace.settings().autosaving(), chosen(600));
    edit_document(&mut app, 2.0);
    std::thread::sleep(Duration::from_millis(50));
    wait_for_save(&mut app);
    assert_eq!(app.controller.save_state(), SaveState::Dirty);
    let soon = Autosaving {
        is_on: true,
        every: Duration::from_millis(1),
    };
    app.save.save_itself(soon);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while app.controller.save_state() != SaveState::Saved {
        assert!(std::time::Instant::now() < until, "срок не действует");
        wait_for_save(&mut app);
    }
    app.change_settings(|own| own.autosave_seconds = 60);
    assert_eq!(app.workspace.settings().autosaving(), chosen(60));
    // Нелепое число из файла прижато к пределу.
    let mut settings = crate::workspace::WorkspaceSettings::clone(app.workspace.settings());
    settings.autosave_seconds = 0;
    assert_eq!(settings.autosaving(), chosen(5));
}

/// Человек, которому двухсот отмен мало или жалко на них памяти, пишет свои числа в файл настроек.
#[test]
fn the_length_of_history_comes_from_the_settings_file() {
    let directory = TempDir::new("history-length");
    let settings = directory.file("workspace.toml");
    let undone_after = |own: &str| {
        std::fs::write(&settings, format!("version = 2\n{own}")).unwrap();
        let mut app = EditorApp::build(
            AppConfig::default(),
            crate::model::project::Project::new(Default::default()),
            (
                crate::workspace::SettingsHome::at(settings.clone()),
                crate::shelves::ShelvesHome::in_memory(),
            ),
            crate::app::services::EngineServices::for_tests(),
        )
        .unwrap();
        for second in 1..=9 {
            let at = Time::try_from_secs_f64(f64::from(second)).unwrap();
            let marker = crate::editor::EditorCommand::AddMarker { at };
            app.controller.apply(marker).unwrap();
        }
        let mut steps = 0;
        while app.controller.can_undo() {
            app.controller.undo().unwrap();
            steps += 1;
        }
        steps
    };
    assert_eq!(undone_after(""), 9);
    assert_eq!(undone_after("[history]\nstates = 4\n"), 3);
}

/// Выбор автосохранения переживает перезапуск редактора.
#[test]
fn autosave_choice_survives_a_restart() {
    let directory = TempDir::new("autosave-choice");
    let settings = directory.file("workspace.toml");
    let start = || {
        let mut app = EditorApp::build(
            AppConfig::default(),
            crate::model::project::Project::new(Default::default()),
            (
                crate::workspace::SettingsHome::at(settings.clone()),
                crate::shelves::ShelvesHome::in_memory(),
            ),
            crate::app::services::EngineServices::for_tests(),
        )
        .unwrap();
        app.keep_settings().unwrap();
        app
    };
    // Окно закрыли сразу после выбора: файл дописывают, когда его уже нет.
    let close = |mut app: EditorApp| {
        app.shut_down();
        let settings = app.settings_home();
        drop(app);
        settings.write_last(&|| false);
    };
    let mut app = start();
    assert!(
        app.save_flow().autosave_enabled(),
        "работа не должна пропадать"
    );
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let _ = run_frame(&Context::default(), &mut app, Vec::new(), 0.6);
    close(app);
    let mut app = start();
    assert!(!app.save_flow().autosave_enabled());
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let notice = app.state.last_notice.clone().unwrap_or_default();
    assert!(
        notice.contains("after you save"),
        "у проекта ещё нет файла: {notice}"
    );
    let _ = run_frame(&Context::default(), &mut app, Vec::new(), 1.1);
    close(app);
    assert!(start().save_flow().autosave_enabled());
}
