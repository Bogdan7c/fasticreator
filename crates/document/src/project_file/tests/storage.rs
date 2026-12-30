//! Запись и чтение настоящих файлов: безопасная замена и причины отказа диска.
//! Здесь проверяется то, что нельзя проверить на байтах: прежний файл остаётся целым,
//! временные файлы не остаются на диске, а отказ диска приходит типизированной причиной.

// Импортируем работу с файлами.
use std::fs;
// Импортируем вид ошибки ввода-вывода.
use std::io;
// Импортируем смену прав доступа: тесты проверяют запрет записи и чтения.
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
// Импортируем системное время: проверяем, что время сохранения приходит от записи.
use std::time::{Duration, SystemTime};

// Импортируем набор данных для второго документа.
use crate::model::fixtures::FixtureId;
// Импортируем вид идентификатора источника.
use crate::model::ids::MediaId;
// Импортируем атомарную запись, чтение, причины отказа и разбор.
use crate::project_file::{
    AtomicProjectWriter, LoadError, LostFile, WriteError, load_document, save_document,
};

// Импортируем общие средства тестов: временный каталог, подставная запись и документы.
use crate::test_support::{FakeWriter, TempDir, fixture_project, project_with_asset_path};

// Проверяем, что записанный файл читается обратно тем же документом.
#[test]
// Тест сохранения и открытия.
fn saved_file_is_read_back_as_the_same_document() {
    // Готовим временный каталог.
    let directory = TempDir::new("save-open");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем документ набора данных.
    let project = fixture_project(FixtureId::Demo);
    // Сохраняем документ настоящей атомарной записью.
    let saved =
        save_document(&project, &path, &AtomicProjectWriter).expect("документ должен сохраняться");
    // Файл записан по тому же пути.
    assert_eq!(saved.path, path);
    // Запись сообщила размер файла.
    assert!(saved.bytes > 0);
    // Читаем файл обратно.
    let loaded = load_document(&path).expect("файл должен читаться");
    // Документ совпал целиком.
    assert_eq!(loaded.document, project);
    // Время сохранения известно: его взяли у файла.
    assert!(loaded.written_at.is_some());
    // В каталоге остался только файл проекта: временных файлов не осталось.
    assert_eq!(directory.entries(), vec!["project.fcreator".to_string()]);
}

// Проверяем, что время успешной записи приходит от записи, а не откуда-то ещё.
#[test]
// Тест времени сохранения.
fn successful_write_time_comes_from_the_writer() {
    // Задаём заведомо отличимое время успешной записи.
    let written_at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_234);
    // Записываем через подставного исполнителя с этим временем.
    let saved = save_document(
        // Документ набора данных.
        &fixture_project(FixtureId::Demo),
        // Путь, по которому «пишет» подставной исполнитель.
        &TempDir::new("writer-time").file("project.fcreator"),
        // Исполнитель сообщает своё время.
        &FakeWriter::reporting(written_at),
    )
    .expect("подставная запись должна удаваться");
    // Время сохранения — ровно то, что сообщила запись.
    assert_eq!(saved.written_at, written_at);
}

// Проверяем, что неудачная запись не портит прежний файл.
#[test]
// Права каталога — понятие Unix: на Windows отказ записи проверяет отсутствующий каталог ниже.
#[cfg(unix)]
// Тест сохранности прежнего файла.
fn failed_write_keeps_previous_file() {
    // Готовим временный каталог.
    let directory = TempDir::new("failed-write");
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Собираем первый документ.
    let first = project_with_asset_path("/media/first.mp4");
    // Сохраняем его: это прежний файл, который должен уцелеть.
    save_document(&first, &path, &AtomicProjectWriter).expect("первая запись должна удаваться");
    // Запрещаем запись в каталог: так выглядит отсутствие доступа к каталогу.
    // Тест предполагает обычного пользователя: под root права каталога не ограничивают запись.
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o500))
        .expect("права каталога должны меняться");
    // Пытаемся сохранить другой документ.
    let second = fixture_project(FixtureId::Vertical);
    // Запись обязана отказать по причине доступа.
    let error = save_document(&second, &path, &AtomicProjectWriter)
        .expect_err("запись в закрытый каталог должна отказать");
    // Причина отказа типизирована: запрет доступа.
    assert!(
        matches!(
            error,
            WriteError::Write {
                kind: io::ErrorKind::PermissionDenied,
                ..
            }
        ),
        "ожидался запрет доступа, получено {error:?}"
    );
    // Возвращаем права, чтобы прочитать результат.
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))
        .expect("права каталога должны возвращаться");
    // Прежний файл цел и содержит первый документ.
    let loaded = load_document(&path).expect("прежний файл должен читаться");
    // Документ не подменился второй записью.
    assert_eq!(loaded.document, first);
}

// Проверяем, что запись в отсутствующий каталог сообщает причину.
#[test]
// Тест отсутствующего каталога.
fn missing_directory_reports_write_error() {
    // Готовим временный каталог.
    let directory = TempDir::new("missing-directory");
    // Путь лежит в каталоге, которого нет.
    let path = directory.file("nested/project.fcreator");
    // Запись обязана отказать с причиной «не найдено».
    let error = save_document(
        // Документ набора данных.
        &fixture_project(FixtureId::Demo),
        // Путь в отсутствующем каталоге.
        &path,
        // Настоящая атомарная запись.
        &AtomicProjectWriter,
    )
    .expect_err("запись в отсутствующий каталог должна отказать");
    // Причина отказа типизирована.
    assert!(
        matches!(
            error,
            WriteError::Write {
                kind: io::ErrorKind::NotFound,
                ..
            }
        ),
        "ожидалось отсутствие каталога, получено {error:?}"
    );
    // Каталог теста остался пустым: временных файлов нет.
    assert!(directory.entries().is_empty());
}

// Проверяем, что путь, занятый каталогом, не затирается и не оставляет мусора.
#[test]
// Тест пути, занятого каталогом.
fn target_path_is_a_directory_reports_write_error() {
    // Готовим временный каталог.
    let directory = TempDir::new("target-directory");
    // Занимаем путь файла проекта каталогом.
    let path = directory.file("project.fcreator");
    fs::create_dir(&path).expect("каталог-заглушка должен создаваться");
    // Запись обязана отказать.
    let error = save_document(
        // Документ набора данных.
        &fixture_project(FixtureId::Demo),
        // Путь, занятый каталогом.
        &path,
        // Настоящая атомарная запись.
        &AtomicProjectWriter,
    )
    .expect_err("замена каталога файлом должна отказать");
    // Причина отказа — отказ записи.
    assert!(
        matches!(error, WriteError::Write { .. }),
        "ожидался отказ записи, получено {error:?}"
    );
    // Каталог-заглушка по-прежнему на месте.
    assert!(path.is_dir());
    // Временный файл убран: в каталоге только сама заглушка.
    assert_eq!(directory.entries(), vec!["project.fcreator".to_string()]);
}

// Проверяем, что отсутствие файла проекта сообщается отдельной причиной.
#[test]
// Тест отсутствующего файла.
fn missing_file_reports_read_error() {
    // Путь в существующем каталоге, но файла нет.
    let path = TempDir::new("missing-file").file("project.fcreator");
    // Чтение обязано отказать с причиной «не найдено».
    assert_eq!(
        load_document(&path),
        Err(LoadError::Read {
            // Путь, по которому читали.
            path,
            // Вид отказа: файла нет.
            kind: io::ErrorKind::NotFound,
        })
    );
}

// Проверяем, что файл без права чтения сообщает причину доступа.
#[test]
// Снять право чтения с файла можно только в Unix.
#[cfg(unix)]
// Тест запрета чтения.
fn unreadable_file_reports_read_error() {
    // Готовим временный каталог.
    let directory = TempDir::new("unreadable");
    // Сохраняем документ, чтобы файл существовал.
    let path = directory.file("project.fcreator");
    save_document(
        // Документ набора данных.
        &fixture_project(FixtureId::Demo),
        // Путь файла проекта.
        &path,
        // Настоящая атомарная запись.
        &AtomicProjectWriter,
    )
    .expect("документ должен сохраняться");
    // Запрещаем чтение файла.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000))
        .expect("права файла должны меняться");
    // Чтение обязано отказать с причиной доступа.
    assert_eq!(
        load_document(&path),
        Err(LoadError::Read {
            // Путь, по которому читали.
            path: path.clone(),
            // Вид отказа: чтение запрещено.
            kind: io::ErrorKind::PermissionDenied,
        })
    );
    // Возвращаем права, чтобы уборка каталога прошла без помех.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .expect("права файла должны возвращаться");
}

// Проверяем, что источник без доступного файла остаётся в документе и помечается неразрешённым.
#[test]
// Тест недоступного источника.
fn unavailable_source_is_kept_and_reported() {
    // Готовим временный каталог.
    let directory = TempDir::new("offline-source");
    // Создаём файл материала: сначала он доступен.
    let media = directory.file("clip.mp4");
    fs::write(&media, b"synthetic").expect("файл материала должен создаваться");
    // Собираем документ, который ссылается на этот файл.
    let project = project_with_asset_path(media.to_str().expect("путь должен быть строкой"));
    // Путь файла проекта.
    let path = directory.file("project.fcreator");
    // Сохраняем документ, пока файл материала на месте.
    save_document(&project, &path, &AtomicProjectWriter).expect("первая запись должна удаваться");
    // Файл материала исчезает.
    fs::remove_file(&media).expect("файл материала должен удаляться");
    // Сохранение недоступного источника не выбрасывает его из файла.
    save_document(&project, &path, &AtomicProjectWriter)
        .expect("сохранение с недоступным источником должно удаваться");
    // Читаем файл обратно.
    let loaded = load_document(&path).expect("файл должен читаться");
    // Источник остался в документе вместе с клипом.
    assert_eq!(loaded.document.media_sources().len(), 1);
    assert_eq!(loaded.document.clip_count(), 1);
    // Документ совпал с сохранённым: путь никуда не пропал.
    assert_eq!(loaded.document, project);
    // Источник помечен неразрешённым: файла по пути больше нет.
    let lost = LostFile {
        media: MediaId::from_value(1),
        path: media.to_str().map(str::to_owned),
    };
    assert_eq!(loaded.lost_files, [lost]);
}

// Проверяем, что доступный источник не считается неразрешённым.
#[test]
// Тест доступного источника.
fn source_with_existing_file_is_resolved() {
    // Готовим временный каталог.
    let directory = TempDir::new("online-source");
    // Создаём файл материала.
    let media = directory.file("clip.mp4");
    fs::write(&media, b"synthetic").expect("файл материала должен создаваться");
    // Готовим путь файла проекта.
    let path = directory.file("project.fcreator");
    // Сохраняем документ со ссылкой на существующий файл.
    save_document(
        // Документ со ссылкой на файл материала.
        &project_with_asset_path(media.to_str().expect("путь должен быть строкой")),
        // Путь файла проекта.
        &path,
        // Настоящая атомарная запись.
        &AtomicProjectWriter,
    )
    .expect("документ должен сохраняться");
    // Читаем файл обратно.
    let loaded = load_document(&path).expect("файл должен читаться");
    // Неразрешённых источников нет.
    assert!(loaded.lost_files.is_empty());
}
