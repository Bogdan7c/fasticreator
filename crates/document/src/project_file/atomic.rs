//! Запись файла проекта на диск.
//! Замена файла безопасна: байты сначала оказываются во временном файле рядом с целевым,
//! дожидаются сброса на диск и только потом одним действием занимают место прежнего файла.
//! Поэтому неудачная запись не портит прежний проект: читатель видит либо старый файл, либо новый.
//!
//! Саму замену выполняет общий модуль [`crate::atomic_file`]: тот же способ использует
//! файл настроек рабочего пространства. Здесь остаётся только язык ошибок файла проекта.

// Импортируем пути: исполнитель записи работает с путями, а не со строками.
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
// Импортируем системное время: время успешной записи берётся в момент замены файла.
use std::time::SystemTime;

// Импортируем причину отказа записи.
use super::error::WriteError;
use super::print::{FilePrint, Found};
// Импортируем кодирование документа в байты файла.
use super::write::{ProjectRecord, encode};
use crate::atomic_file::ReplaceError;

// Результат успешной записи файла проекта.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedFile {
    // Путь, по которому теперь лежит проект.
    pub path: PathBuf,
    // Время успешной записи: именно его показывает состояние сохранения, а не часы отрисовки.
    pub written_at: SystemTime,
    // Сколько байтов записано: нужно отчёту и проверкам.
    pub bytes: usize,
    /// Что теперь лежит в файле.
    pub print: FilePrint,
}

/// Что разрешили заменить на месте файла.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Всё, что бы там ни лежало.
    Anything,
    /// Только то, что оставили там сами. Файла нет вовсе — его пишут заново: ничьей работы это не затрёт, а своя, которую
    /// человек считает сохранённой, без файла осталась бы в одной памяти.
    Known(FilePrint),
    /// То же, но файла нет вовсе — и не нужно: ради того, что пишут, пропавший файл не заводят.
    Present(FilePrint),
    /// Ничего: место должно быть свободно.
    Nothing,
}

impl Over {
    /// Можно ли занять это место сейчас.
    fn check(self, path: &Path) -> Result<(), WriteError> {
        match self {
            Self::Anything => Ok(()),
            Self::Known(known) => match look(path, known)? {
                Lies::Known | Lies::Gone => Ok(()),
            },
            Self::Present(known) => match look(path, known)? {
                Lies::Known => Ok(()),
                Lies::Gone => Err(not_written(path, ErrorKind::NotFound)),
            },
            // Ссылка в никуда тоже занимает имя.
            Self::Nothing if path.symlink_metadata().is_ok() => Err(WriteError::PlaceTaken {
                path: path.to_owned(),
            }),
            Self::Nothing => Ok(()),
        }
    }
}

/// Сколько раз перечитывать файл, который меняют прямо под нами. Не настройка: дважды подряд попадают только в того, кто пишет не
/// переставая, а заменить его работу всё равно нельзя.
const LOOKS: usize = 3;

/// Что лежит на месте, которое собираются занять.
enum Lies {
    Known,
    Gone,
}

/// Сверяет файл с отпечатком `known`. Чтение длится, и за это время файл могли подменить: поэтому последним, перед самой заменой,
/// смотрят, тот ли это ещё файл.
fn look(path: &Path, known: FilePrint) -> Result<Lies, WriteError> {
    for _ in 0..LOOKS {
        // Сверить не с чем — не заменяют: там могла лежать чужая работа.
        let found = Found::at(path).map_err(|error| not_written(path, error.kind()))?;
        let Some(found) = found else {
            return Ok(Lies::Gone);
        };
        if found.print != known {
            return Err(WriteError::Changed {
                path: path.to_owned(),
                found: found.print,
            });
        }
        if found.is_still_at(path) {
            return Ok(Lies::Known);
        }
    }
    Err(not_written(path, ErrorKind::ResourceBusy))
}

fn not_written(path: &Path, kind: ErrorKind) -> WriteError {
    WriteError::Write {
        path: path.to_owned(),
        kind,
    }
}

// Исполнитель записи файла проекта.
// Типаж нужен приложению и тестам: фоновая запись принимает любого исполнителя,
// а настоящая атомарная замена файла остаётся в одном месте.
pub trait ProjectWriter: Send {
    /// Кладёт готовые байты файла по пути и сообщает время успешной записи. `over` сверяют перед самой заменой.
    fn write(&self, path: &Path, bytes: &[u8], over: Over) -> Result<SystemTime, WriteError>;
}

// Настоящая запись файла проекта: временный файл рядом с целевым и атомарная замена.
#[derive(Debug, Default, Clone, Copy)]
pub struct AtomicProjectWriter;

// Реализация атомарной записи.
impl AtomicProjectWriter {
    // Создаём исполнителя записи.
    pub const fn new() -> Self {
        // Исполнитель не хранит состояния: всё нужное приходит в вызове.
        Self
    }
}

// Реализация типажа записи для настоящего файла.
impl ProjectWriter for AtomicProjectWriter {
    /// Байты сначала целиком ложатся во временный файл и на диск, и только потом смотрят, что лежит на месте: между последним
    /// взглядом и заменой остаётся одно переименование. А свободное место занимает сама система, одним движением.
    fn write(&self, path: &Path, bytes: &[u8], over: Over) -> Result<SystemTime, WriteError> {
        if over == Over::Nothing {
            match crate::atomic_file::put_new(path, bytes) {
                Ok(written_at) => return Ok(written_at),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    let path = path.to_owned();
                    return Err(WriteError::PlaceTaken { path });
                }
                // Бывают папки, где так не умеют: облачная, сетевая. Проект туда всё равно кладут, а место смотрят вплотную к переезду.
                // Причина другая — та же запись назовёт её ещё раз.
                Err(_) => {}
            }
        }
        crate::atomic_file::replace_if(path, bytes, || over.check(path)).map_err(|refused| {
            match refused {
                ReplaceError::Disk(error) => not_written(path, error.kind()),
                ReplaceError::Refused(why) => why,
            }
        })
    }
}

/// Сохраняет документ по пути, что бы там ни лежало: место выбрал тот, кто зовёт.
pub fn save_document<'a>(
    record: impl Into<ProjectRecord<'a>>,
    path: &Path,
    writer: &dyn ProjectWriter,
) -> Result<SavedFile, WriteError> {
    save_over(record, path, Over::Anything, writer)
}

/// Сохраняет документ, если на этом месте лежит то, что разрешили заменить.
pub fn save_over<'a>(
    record: impl Into<ProjectRecord<'a>>,
    path: &Path,
    over: Over,
    writer: &dyn ProjectWriter,
) -> Result<SavedFile, WriteError> {
    // Сначала превращаем документ в текст файла: ошибка кодирования не трогает диск.
    let bytes = encode(record)?;
    put(&bytes, path, over, writer)
}

/// Кладёт готовый текст файла.
pub(super) fn put(
    bytes: &[u8],
    path: &Path,
    over: Over,
    writer: &dyn ProjectWriter,
) -> Result<SavedFile, WriteError> {
    let written_at = writer.write(path, bytes, over)?;
    Ok(SavedFile {
        path: path.to_path_buf(),
        written_at,
        bytes: bytes.len(),
        print: FilePrint::of(bytes),
    })
}
