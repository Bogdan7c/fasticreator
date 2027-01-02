//! Запись файла проекта на диск.
//! Замена файла безопасна: байты сначала оказываются во временном файле рядом с целевым,
//! дожидаются сброса на диск и только потом одним действием занимают место прежнего файла.
//! Поэтому неудачная запись не портит прежний проект: читатель видит либо старый файл, либо новый.
//!
//! Саму замену выполняет общий модуль [`crate::atomic_file`]: тот же способ использует
//! файл настроек рабочего пространства. Здесь остаётся только язык ошибок файла проекта.

use crate::disk;
use std::cell::Cell;
// Импортируем пути: исполнитель записи работает с путями, а не со строками.
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
// Импортируем системное время: время успешной записи берётся в момент замены файла.
use std::time::SystemTime;

// Импортируем причину отказа записи.
use super::error::WriteError;
use super::print::{FilePrint, Found};
// Импортируем кодирование документа в байты файла.
use super::write::{ProjectRecord, encode};
use crate::atomic_file::{ReplaceError, is_unconfirmed};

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
    /// То же, но писать заново можно только на тот же диск. Тот, где файл жил, могли и отключить: на месте папки тогда пустая точка подключения, и новый файл лёг бы мимо него.
    Ours(FilePrint, Option<DiskNumber>),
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
            Self::Ours(known, disk) => match look(path, known)? {
                Lies::Gone if disk.is_some_and(|disk| !disk.is_under(path)) => {
                    Err(WriteError::PlaceIsGone {
                        path: path.to_owned(),
                    })
                }
                Lies::Known | Lies::Gone => Ok(()),
            },
            Self::Present(known) => match look(path, known)? {
                Lies::Known => Ok(()),
                Lies::Gone => Err(not_written(path, ErrorKind::NotFound)),
            },
            // Ссылка в никуда тоже занимает имя.
            Self::Nothing if disk::symlink_metadata(path).is_ok() => Err(WriteError::PlaceTaken {
                path: path.to_owned(),
            }),
            Self::Nothing => Ok(()),
        }
    }
}

/// На каких основаниях заменяют файл: что разрешили заменить и нужна ли ещё сама замена.
#[derive(Clone, Copy)]
pub struct Grounds<'a> {
    pub over: Over,
    /// Спрашивают последним, когда новый файл уже на диске, а ждать больше нечего. Сказал «да» — замену уже не отменить.
    is_wanted: &'a dyn Fn() -> bool,
}

impl<'a> Grounds<'a> {
    pub const fn new(over: Over, is_wanted: &'a dyn Fn() -> bool) -> Self {
        Self { over, is_wanted }
    }
}

impl From<Over> for Grounds<'static> {
    /// Передумать некому: ждёт тот, кто и просил.
    fn from(over: Over) -> Self {
        Self::new(over, &|| true)
    }
}

/// Диск, на котором лежит папка файла. Сверяют его только в пределах одного запуска: после перезагрузки номера другие.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskNumber(u64);

impl DiskNumber {
    /// `None` — папки нет или система номера не говорит.
    pub fn under(file: &Path) -> Option<Self> {
        let folder = file.parent()?;
        #[cfg(any(test, feature = "test-support"))]
        if disk::watched::is_on_another_disk(folder) {
            return Some(Self(u64::MAX));
        }
        #[cfg(unix)]
        return {
            use std::os::unix::fs::MetadataExt as _;
            disk::metadata(folder).ok().map(|folder| Self(folder.dev()))
        };
        #[cfg(not(unix))]
        disk::exists(folder)
            .ok()
            .filter(|is_there| *is_there)
            .map(|_| Self(0))
    }

    /// Он ли под этим файлом и сейчас. Не узнать — не он.
    pub fn is_under(self, file: &Path) -> bool {
        Self::under(file) == Some(self)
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
// Пишут и несколько потоков сразу: одна запись бывает и зависшей, а следующая её не ждёт.
pub trait ProjectWriter: Send + Sync {
    /// Кладёт готовые байты файла по пути и сообщает время успешной записи. Основания сверяют перед самой заменой.
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        grounds: Grounds<'_>,
    ) -> Result<SystemTime, WriteError>;
}

/// Тот же исполнитель, но от записи можно и отступиться: файл он заменит, только если `is_wanted` в последний миг скажет «да».
pub struct WhileWanted<'a> {
    pub writer: &'a dyn ProjectWriter,
    pub is_wanted: &'a (dyn Fn() -> bool + Sync),
}

impl ProjectWriter for WhileWanted<'_> {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        grounds: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        let is_wanted = || (grounds.is_wanted)() && (self.is_wanted)();
        self.writer
            .write(path, bytes, Grounds::new(grounds.over, &is_wanted))
    }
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
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        grounds: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        let Grounds { over, is_wanted } = grounds;
        let not_wanted = || WriteError::NoLongerWanted {
            path: path.to_owned(),
        };
        if over == Over::Nothing {
            // Язык ошибок у чужого модуля свой, поэтому о передуманном помнят здесь.
            let is_refused = Cell::new(false);
            let may_put = || {
                is_refused.set(!is_wanted());
                match is_refused.get() {
                    true => Err(io::Error::from(ErrorKind::Interrupted)),
                    false => Ok(()),
                }
            };
            return crate::atomic_file::put_if_free(path, bytes, &may_put).map_err(|error| {
                match error.kind() {
                    _ if is_refused.get() => not_wanted(),
                    ErrorKind::AlreadyExists => {
                        let path = path.to_owned();
                        WriteError::PlaceTaken { path }
                    }
                    _ => not_written_by((path, bytes), &error),
                }
            });
        }
        let may_replace = || {
            over.check(path)?;
            is_wanted().then_some(()).ok_or_else(not_wanted)
        };
        crate::atomic_file::replace_if(path, bytes, may_replace).map_err(|refused| match refused {
            ReplaceError::Disk(error) => not_written_by((path, bytes), &error),
            ReplaceError::Refused(why) => why,
        })
    }
}

/// Отказ диска на языке файла проекта. Новый файл мог уже и встать на место, а до диска дойти не успел: это говорят отдельно.
fn not_written_by((path, bytes): (&Path, &[u8]), error: &io::Error) -> WriteError {
    match is_unconfirmed(error) {
        true => WriteError::NotConfirmed {
            path: path.to_owned(),
            kind: error.kind(),
            now: FilePrint::of(bytes),
        },
        false => not_written(path, error.kind()),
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
    let written_at = writer.write(path, bytes, over.into())?;
    Ok(SavedFile {
        path: path.to_path_buf(),
        written_at,
        bytes: bytes.len(),
        print: FilePrint::of(bytes),
    })
}
