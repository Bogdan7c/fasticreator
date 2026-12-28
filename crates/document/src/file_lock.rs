//! Замок на открытом файле: держит его один хозяин на все программы и компьютеры, которым этот файл виден.
//!
//! Замок системный и живёт вместе с открытым файлом: упала программа или её убили — он свободен в тот же миг, и ничьей помощи для
//! этого не нужно. Висит он на пустом соседнем файле `.имя.lock`, а не на самом: сам при каждой записи заменяют новым, и замок
//! остался бы на прежнем, а на сетевых дисках Windows запертого файла не прочёл бы никто другой.
//!
//! Уходя, хозяин соседний файл убирает. Остаётся он только после падения и ничего не значит: следующий хозяин займёт его и уберёт
//! за собой. Права у него те же, что у самого файла: кому можно открыть проект, тому можно увидеть и то, что он занят.
use crate::file_look;
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// Сколько раз пробовать, когда прежний хозяин уходит в тот же миг. Не настройка: за каждой неудачей стоит чей-то успех, и столько
/// подряд их не бывает.
const TRIES: usize = 100;

#[derive(Debug)]
pub struct FileLock {
    file: File,
    path: PathBuf,
}

/// Почему замка у нас нет.
#[derive(Debug)]
pub enum NoLock {
    /// Файл держит другой.
    Taken,
    /// Замок есть, а прочесть его нам не дают: его завёл другой пользователь. Держит ли он кого-нибудь, не узнать, поэтому считают,
    /// что держит.
    Unreadable,
    /// Замков здесь не бывает: папка только для чтения, или диск их не знает.
    Unavailable(io::Error),
}

impl FileLock {
    /// Запирает файл `path`. Сам файл не трогает, и его может ещё не быть. Никого не ждёт.
    pub fn take(path: &Path) -> Result<Self, NoLock> {
        let beside = beside(path);
        for _ in 0..TRIES {
            let Some((file, whose)) = open(&beside, path)? else {
                continue;
            };
            let lock = Self {
                file,
                path: beside.clone(),
            };
            match lock.file.try_lock() {
                // Прежний хозяин мог убрать файл между тем, как мы его открыли и заперли: такой замок никого не удержит.
                Ok(()) if lock.is_held() => return Ok(lock),
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => {
                    lock.leave_alone();
                    return Err(NoLock::Taken);
                }
                Err(TryLockError::Error(error)) => {
                    if whose != Whose::Ours {
                        lock.leave_alone();
                    }
                    return Err(match whose {
                        // Некоторые сети запирают только то, во что можно писать.
                        Whose::ReadOnly => NoLock::Unreadable,
                        Whose::Ours | Whose::Shared => NoLock::Unavailable(error),
                    });
                }
            }
        }
        Err(NoLock::Taken)
    }

    /// Держит ли этот замок ещё кого-нибудь. Соседний файл могли убрать, например, уборщик или облачная папка: тогда следующий
    /// запрёт уже другой файл и о нас не узнает.
    pub fn is_held(&self) -> bool {
        is_same_file(&self.file, &self.path)
    }

    /// Закрывает файл, не убирая его: он чужой.
    fn leave_alone(mut self) {
        self.path = PathBuf::new();
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // Убирают запертым: кто успел открыть этот же файл, увидит, что по имени его больше нет, и начнёт заново.
        if !self.path.as_os_str().is_empty() && self.is_held() {
            // Не убралось — не беда: пустой файл никого не держит.
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Имя соседнего файла. Начинается с точки: в папке проекта его не видно.
fn beside(path: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(".lock");
    path.with_file_name(name)
}

/// Кто завёл соседний файл и что нам с ним можно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// Мы сами и только что.
    Ours,
    /// Не мы, но писать в него можно и нам.
    Shared,
    /// Другой пользователь: писать туда нам нельзя, да и незачем.
    ReadOnly,
}

/// Открывает файл замка `path`, соседа файла `film`. `None` — его как раз убрали: пробуют снова.
fn open(path: &Path, film: &Path) -> Result<Option<(File, Whose)>, NoLock> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    match options.clone().create_new(true).open(path) {
        Ok(file) => {
            // Самого файла может ещё и не быть.
            if let Ok(film) = fs::metadata(film) {
                file_look::take_after(&file, &film);
            }
            return Ok(Some((file, Whose::Ours)));
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(NoLock::Unavailable(error)),
    }
    let is_refused = |error: &io::Error| error.kind() == ErrorKind::PermissionDenied;
    let opened = match options.open(path) {
        Err(error) if is_refused(&error) => File::open(path).map(|file| (file, Whose::ReadOnly)),
        opened => opened.map(|file| (file, Whose::Shared)),
    };
    match opened {
        Ok(opened) => Ok(Some(opened)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) if is_refused(&error) => Err(NoLock::Unreadable),
        Err(error) => Err(NoLock::Unavailable(error)),
    }
}

#[cfg(unix)]
fn is_same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let place =
        |known: io::Result<fs::Metadata>| known.ok().map(|known| (known.dev(), known.ino()));
    let own = place(file.metadata());
    own.is_some() && own == place(fs::metadata(path))
}

/// Здесь открытый файл из-под имени не уводят.
#[cfg(not(unix))]
fn is_same_file(_: &File, path: &Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn is_taken(path: &Path) -> bool {
        matches!(FileLock::take(path), Err(NoLock::Taken))
    }

    #[test]
    fn only_one_holds_a_file_and_nothing_is_left_beside_it() {
        let folder = TempDir::new("file-lock");
        let film = folder.file("film.fcreator");
        let lock = FileLock::take(&film).unwrap();
        assert!(is_taken(&film));
        assert!(
            FileLock::take(&folder.file("other.fcreator")).is_ok(),
            "соседний проект свободен"
        );
        drop(lock);
        assert!(folder.entries().is_empty(), "{:?}", folder.entries());
        assert!(FileLock::take(&film).is_ok());
    }

    /// Файл замка остался после падения прежнего хозяина. Он никого не держит, и новый хозяин убирает его за собой.
    #[test]
    fn a_leftover_file_holds_nobody() {
        let folder = TempDir::new("file-lock-leftover");
        let film = folder.file("film.fcreator");
        fs::write(beside(&film), "").unwrap();
        let lock = FileLock::take(&film).unwrap();
        assert!(is_taken(&film));
        drop(lock);
        assert!(folder.entries().is_empty());
    }

    /// Соседний файл убрали из-под хозяина, и его место занял другой. Прежний это видит, а чужого файла не убирает.
    #[test]
    fn a_lock_without_its_file_is_not_a_lock() {
        let folder = TempDir::new("file-lock-lost");
        let film = folder.file("film.fcreator");
        let first = FileLock::take(&film).unwrap();
        fs::remove_file(beside(&film)).unwrap();
        assert!(!first.is_held());
        let second = FileLock::take(&film).unwrap();
        drop(first);
        assert!(second.is_held());
        assert!(is_taken(&film));
    }

    /// Толпа берёт и отпускает один замок: двоих сразу у него не бывает.
    #[test]
    fn two_never_hold_it_at_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let folder = TempDir::new("file-lock-crowd");
        let film = folder.file("film.fcreator");
        let (inside, turns) = (AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    while turns.load(Ordering::Relaxed) < 20_000 {
                        let Ok(lock) = FileLock::take(&film) else {
                            continue;
                        };
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        turns.fetch_add(1, Ordering::Relaxed);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                        drop(lock);
                    }
                });
            }
        });
        assert!(folder.entries().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_without_the_right_to_write_has_no_locks() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = TempDir::new("file-lock-read-only");
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let taken = FileLock::take(&folder.file("film.fcreator"));
        assert!(matches!(taken, Err(NoLock::Unavailable(_))), "{taken:?}");
    }

    /// Общая папка, и замок в ней завёл другой пользователь. Не прочесть его — не значит, что проект свободен.
    #[cfg(unix)]
    #[test]
    fn a_lock_that_cannot_be_read_is_not_a_free_file() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = TempDir::new("file-lock-of-another");
        let film = folder.file("film.fcreator");
        fs::write(&film, "").unwrap();
        fs::write(beside(&film), "").unwrap();
        let allow = |mode| {
            fs::set_permissions(beside(&film), fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o000);
        let taken = FileLock::take(&film);
        assert!(matches!(taken, Err(NoLock::Unreadable)), "{taken:?}");
        assert!(beside(&film).exists(), "чужого не убирают");
        // Читать можно, а писать нет: этого замку хватает.
        allow(0o444);
        let lock = FileLock::take(&film).unwrap();
        assert!(is_taken(&film));
        drop(lock);
    }

    /// Кому можно открыть проект, тому видно и то, что он занят.
    #[cfg(unix)]
    #[test]
    fn a_lock_is_as_open_as_the_file_it_guards() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = TempDir::new("file-lock-rights");
        let film = folder.file("film.fcreator");
        fs::write(&film, "").unwrap();
        for mode in [0o664, 0o600] {
            fs::set_permissions(&film, fs::Permissions::from_mode(mode)).unwrap();
            let lock = FileLock::take(&film).unwrap();
            let now = fs::metadata(beside(&film)).unwrap().permissions().mode() & 0o777;
            assert_eq!(now, mode, "{now:o}");
            drop(lock);
        }
    }
}
