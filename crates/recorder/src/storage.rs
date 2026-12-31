//! Куда ложатся файлы. Порт нужен, чтобы полный, медленный или отключённый диск проверялся без него, а
//! платформа со своим хранилищем приносила своё.
mod regular;

pub use regular::{Links, open as open_regular};

use std::{
    fs::{self, File, TryLockError},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredFile {
    pub name: String,
    pub bytes: u64,
    /// `None` — хранилище времени не помнит.
    pub modified: Option<SystemTime>,
}

/// Файл, в который дописывают.
pub trait Sink: Write + Send {
    /// Дожидается, пока записанное окажется на носителе.
    fn settle(&mut self) -> io::Result<()>;
}

/// Можно ли писать в папку.
pub enum Claim {
    /// Папка наша, пока жива отметка. Гибель программы её тоже снимает.
    Ours(Box<dyn Send>),
    /// В неё пишет кто-то другой: другая программа или другой рекордер.
    Busy,
}

/// Одна папка. Имена файлов плоские: без разделителей пути.
pub trait Storage: Send {
    /// Занимает папку для записи. У журнала один пишущий: только так квота верна, а очистка не стирает файл,
    /// в который кто-то ещё пишет. Не ждёт. Чтению папка не нужна и занятая.
    fn claim(&mut self) -> io::Result<Claim>;
    /// Обычные файлы папки: ни ссылок, ни каналов, ни вложенных папок здесь нет. Папки ещё нет — пусто, а не ошибка.
    fn files(&mut self) -> io::Result<Vec<StoredFile>>;
    /// Заводит новый файл и, если надо, саму папку. Существующий файл не затирает.
    fn create(&mut self, name: &str) -> io::Result<Box<dyn Sink>>;
    /// Не обычный файл — отказ: идти по ссылке и ждать на канале здесь нельзя.
    fn open(&mut self, name: &str) -> io::Result<Box<dyn Read>>;
    fn remove(&mut self, name: &str) -> io::Result<()>;
    /// Сколько места осталось на носителе. `None` — хранилище не говорит.
    fn free_bytes(&mut self) -> Option<u64> {
        None
    }
}

/// Все папки. Пока приёмник на диске выключен, крейт не обращается сюда вовсе.
pub trait Storages: Send + Sync {
    /// Ничего не создаёт: папка появляется вместе с первым файлом.
    fn folder(&self, path: &Path) -> io::Result<Box<dyn Storage>>;
    /// Есть ли по этому пути хоть что-нибудь.
    fn is_taken(&self, path: &Path) -> io::Result<bool>;
    /// Заводит новую папку. Такая уже есть, чья бы она ни была, — отказ [`AlreadyExists`](io::ErrorKind::AlreadyExists).
    fn create_folder(&self, path: &Path) -> io::Result<Box<dyn Storage>>;
    /// Переименовывает готовую папку одним действием: видно её либо целиком, либо никак. Место занято — тот же отказ, и занявшее его
    /// цело.
    fn publish(&self, ready: &Path, target: &Path) -> io::Result<()>;
    /// Убирает пустую папку. Её нет — уже хорошо, а с содержимым — отказ: чужого рекордер не стирает.
    fn remove_empty(&self, path: &Path) -> io::Result<()>;
}

/// Обычные файлы системы.
#[derive(Clone, Copy, Debug, Default)]
pub struct Folders;

struct Folder(PathBuf);

impl Folder {
    /// Имя приходит и из чужого пакета, поэтому увести запись или чтение в другую папку оно не может.
    fn path(&self, name: &str) -> io::Result<PathBuf> {
        if is_flat(name) {
            Ok(self.0.join(name))
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "имя файла выводит из папки",
            ))
        }
    }
}

/// Имя одного файла без пути, одинаково понятное на всех системах.
pub(crate) fn is_flat(name: &str) -> bool {
    let is_plain =
        |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_' | '.');
    !name.is_empty() && !name.starts_with('.') && name.chars().all(is_plain)
}

fn if_missing<Found>(found: io::Result<Found>, missing: Found) -> io::Result<Found> {
    match found {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(missing),
        found => found,
    }
}

impl Sink for File {
    fn settle(&mut self) -> io::Result<()> {
        self.sync_all()
    }
}

/// Файл, замок на котором означает «сюда пишут». Сам он пуст и остаётся в папке: удалить его, не подставив
/// того, кто открывает его в этот миг, нельзя.
const LOCK: &str = "recorder.lock";

impl Storage for Folder {
    fn claim(&mut self) -> io::Result<Claim> {
        fs::create_dir_all(&self.0)?;
        let lock = regular::open_or_create(&self.0.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => Ok(Claim::Ours(Box::new(lock))),
            Err(TryLockError::WouldBlock) => Ok(Claim::Busy),
            // Система или носитель замков не знают вовсе. Отказать значило бы не писать там никогда, поэтому
            // за единственность пишущего отвечает тот, кто назвал папку.
            Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => {
                Ok(Claim::Ours(Box::new(lock)))
            }
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    fn files(&mut self) -> io::Result<Vec<StoredFile>> {
        let Some(folder) = if_missing(fs::read_dir(&self.0).map(Some), None)? else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for file in folder {
            let file = file?;
            // Файл мог исчезнуть между перечислением и вопросом о нём. О ссылке здесь спрашивают её саму.
            let Some(about) = if_missing(file.metadata().map(Some), None)? else {
                continue;
            };
            if let (true, Ok(name)) = (about.is_file(), file.file_name().into_string()) {
                files.push(StoredFile {
                    name,
                    bytes: about.len(),
                    modified: about.modified().ok(),
                });
            }
        }
        Ok(files)
    }

    fn create(&mut self, name: &str) -> io::Result<Box<dyn Sink>> {
        let path = self.path(name)?;
        fs::create_dir_all(&self.0)?;
        Ok(Box::new(File::create_new(path)?))
    }

    fn open(&mut self, name: &str) -> io::Result<Box<dyn Read>> {
        Ok(Box::new(regular::open(&self.path(name)?, Links::Refuse)?))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        if_missing(fs::remove_file(self.path(name)?), ())
    }
}

impl Storages for Folders {
    fn folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        Ok(Box::new(Folder(path.to_path_buf())))
    }

    fn is_taken(&self, path: &Path) -> io::Result<bool> {
        path.try_exists()
    }

    fn create_folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        if let Some(around) = path.parent() {
            fs::create_dir_all(around)?;
        }
        fs::create_dir(path)?;
        self.folder(path)
    }

    fn publish(&self, ready: &Path, target: &Path) -> io::Result<()> {
        // Прежнее имя остаётся рядом только у файла, а здесь папка.
        free_place::settle(ready, target).map(drop)
    }

    fn remove_empty(&self, path: &Path) -> io::Result<()> {
        if_missing(fs::remove_dir(path), ())
    }
}
