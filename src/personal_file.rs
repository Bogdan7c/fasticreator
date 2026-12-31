//! Как правят личный файл человека, когда рядом с тем же файлом работают другой редактор, чужая программа и рука в редакторе текста.
//!
//! Правка всегда одна и та же: под замком прочесть то, что лежит сейчас, наложить на него своё и заменить файл, сверив вплотную к
//! переименованию, что его за это время никто не записал. Поэтому двое не теряют работы друг друга, а файл, которого программа не
//! поняла, остаётся нетронутым: до записи дело не доходит.
use crate::atomic_file::{self, ReplaceError};
use document::{
    file_lock::{FileLock, NoLock},
    file_stamp::FileStamp,
};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Что делать, когда имя уже занято другим.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfTaken {
    Refuse,
    /// Заменить лежащее: просящий знает, что оно там есть.
    Replace,
    /// Положить рядом под именем с номером.
    AddNumber,
}

/// Номера для одноимённых вещей. Предел нужен, чтобы перебор имён кончался.
pub const NAMESAKES: std::ops::RangeInclusive<u32> = 2..=1000;

/// Почему файл прежний.
#[derive(Debug)]
pub enum Unwritten<Why> {
    /// Отказалась сама правка.
    Refused(Why),
    /// Лежащего сейчас не прочесть.
    NotRead(io::Error),
    /// На месте файла ссылка, а на том её конце ничего нет: диск не подключён или папку переставили. Файлом её не подменяют.
    LinkLeadsNowhere {
        to: PathBuf,
    },
    NotWritten(io::Error),
}

/// Чем правка кончилась.
pub struct Next<Out> {
    /// Новое содержимое. `None` — файл уже такой, и трогать его незачем.
    pub text: Option<String>,
    pub out: Out,
}

/// Столько раз подряд файл успевал сменить кто-то другой. Не настройка: дальше ждут следующего раза.
const MOST_TRIES: usize = 8;
/// Сколько ждать другую программу. Не настройка: замок держат, пока пишут один маленький файл.
const OTHERS_FINISH_WITHIN: Duration = Duration::from_secs(3);
/// Как часто пробовать снова: замок с крайним сроком ждать не умеет.
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// Правка легла.
pub struct Rewritten<Out> {
    pub out: Out,
    /// Приметы файла, в котором лежит именно то, что записали или прочли мы. `None` — таких не назвать: файл уже сменил кто-то ещё.
    pub stamp: Option<FileStamp>,
}

/// Больше личных файлов не бывает: в них имена и числа. Не настройка: предел бережёт память программы от файла, который положили на это
/// место по ошибке.
pub const LARGEST_FILE: u64 = 64 << 20;

/// Читает личный файл. Огромный и то, что файлом не является, не читают вовсе: канал или устройство не кончились бы никогда.
pub fn read_text(path: &Path) -> io::Result<String> {
    let facts = fs::metadata(path)?;
    if !facts.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    if facts.len() > LARGEST_FILE {
        return Err(ErrorKind::FileTooLarge.into());
    }
    fs::read_to_string(path)
}

/// Приметы файла, если в нём лежит `text`. Смотрят на них до чтения: сменил его кто-то посередине — в следующий раз файл покажется
/// новым, а не нашим.
fn stamp_of(path: &Path, text: &str) -> Option<FileStamp> {
    let stamp = FileStamp::at(path)?;
    let is_ours = read_text(path).is_ok_and(|now| now == text);
    is_ours.then_some(stamp)
}

/// Правит файл `path`. `next` получает то, что лежит в нём сейчас (`None` — файла нет), и отдаёт новое содержимое. Успел кто-то
/// записать файл посередине — `next` зовут снова, уже с его работой.
pub fn rewrite<Out, Why>(
    path: &Path,
    mut next: impl FnMut(Option<String>) -> Result<Next<Out>, Why>,
) -> Result<Rewritten<Out>, Unwritten<Why>> {
    // Личные файлы держат и ссылкой в свою папку с настройками: ссылка должна остаться ссылкой.
    let real = real_place(path).map_err(|why| match why {
        NoPlace::LinkLeadsNowhere { to } => Unwritten::LinkLeadsNowhere { to },
        NoPlace::Unreachable(error) => Unwritten::NotWritten(error),
    })?;
    if let Some(folder) = real.parent() {
        fs::create_dir_all(folder).map_err(Unwritten::NotWritten)?;
    }
    let _turn = take_turn(&real).map_err(Unwritten::NotWritten)?;
    for _ in 0..MOST_TRIES {
        let before = FileStamp::at(&real);
        let text = match read_text(&real) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(Unwritten::NotRead(error)),
        };
        let Next { text, out } = next(text).map_err(Unwritten::Refused)?;
        let Some(text) = text else {
            let stamp = before;
            return Ok(Rewritten { out, stamp });
        };
        // Больше предела не прочли бы и мы сами: полка или настройки пропали бы целиком. Лучше не записать одну вещь.
        if text.len() as u64 > LARGEST_FILE {
            return Err(Unwritten::NotWritten(ErrorKind::FileTooLarge.into()));
        }
        // Редактор текста замков не знает: сохранили в нём, пока мы считали, — накладываем заново, уже на его работу. Сверяют
        // вплотную к переименованию, как и файл проекта: незаметной остаётся только запись между двумя соседними вызовами.
        let is_same = || {
            let is_same = FileStamp::at(&real) == before;
            is_same.then_some(()).ok_or(())
        };
        match atomic_file::replace_if(&real, text.as_bytes(), is_same) {
            Ok(_) => {
                let stamp = stamp_of(&real, &text);
                return Ok(Rewritten { out, stamp });
            }
            Err(ReplaceError::Refused(())) => {}
            Err(ReplaceError::Disk(error)) => return Err(Unwritten::NotWritten(error)),
        }
    }
    Err(Unwritten::NotWritten(ErrorKind::ResourceBusy.into()))
}

/// Очередь на запись: пока идёт одна, другая программа ждёт, а потом читает уже новое. `None` — замков в этой папке не бывает:
/// тогда хватает сверки перед самой заменой.
pub fn take_turn(path: &Path) -> io::Result<Option<FileLock>> {
    let until = Instant::now() + OTHERS_FINISH_WITHIN;
    loop {
        match FileLock::take(path) {
            Ok(lock) => return Ok(Some(lock)),
            Err(NoLock::Unavailable(_)) => return Ok(None),
            Err(NoLock::Taken | NoLock::Unreadable) if Instant::now() < until => {
                std::thread::sleep(TRIES_EVERY);
            }
            Err(NoLock::Taken) => return Err(ErrorKind::ResourceBusy.into()),
            Err(NoLock::Unreadable) => return Err(ErrorKind::PermissionDenied.into()),
        }
    }
}

/// Файл лёг на полку-папку.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub path: PathBuf,
    /// `false` — этот самый файл уже лежал.
    pub is_new: bool,
}

/// Кладёт файл `name` в папку `folder`. Другой файл с этим именем остаётся на месте, что бы ни просили: `None` — имя занято, а номера
/// не разрешили.
pub fn keep_file(
    folder: &Path,
    name: &Path,
    bytes: &[u8],
    if_taken: IfTaken,
) -> io::Result<Option<Kept>> {
    fs::create_dir_all(folder)?;
    let _turn = take_turn(&folder.join(FOLDER_LOCK))?;
    let part = |part: Option<&std::ffi::OsStr>| {
        let part = part.unwrap_or_default();
        part.to_string_lossy().into_owned()
    };
    let (stem, extension) = (part(name.file_stem()), part(name.extension()));
    let numbered = NAMESAKES.map(|number| format!("{stem} {number}.{extension}"));
    let mut names = std::iter::once(format!("{stem}.{extension}")).chain(numbered);
    let mut place = names.next().map(|name| folder.join(name));
    while let Some(tried) = place {
        // Ссылка в никуда тоже занимает имя.
        let is_free = match tried.symlink_metadata() {
            Ok(_) => false,
            Err(error) if error.kind() == ErrorKind::NotFound => true,
            Err(error) => return Err(error),
        };
        let is_new = is_free && {
            match atomic_file::put_new(&tried, bytes) {
                Ok(_) => true,
                // Пока писали, место заняли: смотрят, чем, и решают заново.
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                    place = Some(tried);
                    continue;
                }
                Err(error) => return Err(error),
            }
        };
        // Этот самый файл могли класть и раньше.
        if is_new || holds(&tried, bytes)? {
            return Ok(Some(Kept {
                path: tried,
                is_new,
            }));
        }
        if if_taken != IfTaken::AddNumber {
            return Ok(None);
        }
        place = names.next().map(|name| folder.join(name));
    }
    Ok(None)
}

/// Лежит ли там ровно это. Файл другой длины читать незачем, каким бы огромным он ни был.
pub fn holds(place: &Path, bytes: &[u8]) -> io::Result<bool> {
    let facts = fs::metadata(place);
    let is_alike = facts.is_ok_and(|facts| facts.is_file() && facts.len() == bytes.len() as u64);
    Ok(is_alike && fs::read(place)? == bytes)
}

/// Имя, на котором висит замок папки: сам он — скрытый файл рядом с тем, что в ней лежит.
pub const FOLDER_LOCK: &str = "shelf";

/// Почему до файла не дойти.
#[derive(Debug)]
pub enum NoPlace {
    LinkLeadsNowhere { to: PathBuf },
    Unreachable(io::Error),
}

/// Файл, на который указывает этот путь. Нет ещё никакого — им станет сам путь.
pub fn real_place(path: &Path) -> Result<PathBuf, NoPlace> {
    match fs::canonicalize(path) {
        Ok(real) => Ok(real),
        Err(error) if error.kind() == ErrorKind::NotFound => match fs::read_link(path) {
            Ok(to) => Err(NoPlace::LinkLeadsNowhere { to }),
            Err(_) => Ok(path.to_owned()),
        },
        Err(error) => Err(NoPlace::Unreachable(error)),
    }
}

#[cfg(test)]
mod tests;
