//! Замок на открытом файле: держит его один хозяин на все программы и компьютеры, которым этот файл виден.
//!
//! Замок системный и живёт вместе с открытым файлом: упала программа или её убили — он свободен в тот же миг, и ничьей помощи для
//! этого не нужно. Висит он на пустом соседнем файле `.имя.lock`, а не на самом: сам при каждой записи заменяют новым, и замок
//! остался бы на прежнем, а на сетевых дисках Windows запертого файла не прочёл бы никто другой.
//!
//! Уходя, хозяин соседний файл убирает. Остаётся он только после падения и ничего не значит: следующий хозяин займёт его и уберёт
//! за собой.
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
    /// Замков здесь не бывает: папка только для чтения, или диск их не знает.
    Unavailable(io::Error),
}

impl FileLock {
    /// Запирает файл `path`. Сам файл не трогает, и его может ещё не быть. Никого не ждёт.
    pub fn take(path: &Path) -> Result<Self, NoLock> {
        let beside = beside(path);
        for _ in 0..TRIES {
            let (file, is_ours) = open(&beside).map_err(NoLock::Unavailable)?;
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
                    if !is_ours {
                        lock.leave_alone();
                    }
                    return Err(NoLock::Unavailable(error));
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

/// Открывает соседний файл и отвечает, завели ли его мы.
fn open(path: &Path) -> io::Result<(File, bool)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    match options.clone().create_new(true).open(path) {
        Ok(file) => return Ok((file, true)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let opened = match options.clone().create(true).truncate(false).open(path) {
        // Его завёл другой пользователь: писать туда нам нельзя, но и незачем.
        Err(error) if error.kind() == ErrorKind::PermissionDenied => File::open(path),
        opened => opened,
    };
    opened.map(|file| (file, false))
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
}
