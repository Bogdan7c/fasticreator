//! Замок на открытом файле: держит его один хозяин на все программы и компьютеры, которым этот файл виден.
//!
//! Замок системный и живёт вместе с открытым файлом: упала программа или её убили — он свободен в тот же миг, и ничьей помощи для
//! этого не нужно. Висит он на пустом соседнем файле `.имя.lock`, а не на самом: сам при каждой записи заменяют новым, и замок
//! остался бы на прежнем, а на сетевых дисках Windows запертого файла не прочёл бы никто другой.
//!
//! Уходя, хозяин соседний файл убирает. Остаётся он только после падения и ничего не значит: следующий хозяин займёт его и уберёт
//! за собой. Права у него те же, что у самого файла: кому можно открыть проект, тому можно увидеть и то, что он занят.
use crate::{
    atomic_file,
    disk::{self, File, Op, TryLockError},
    file_look,
};
use std::{
    fs::OpenOptions,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// Сколько раз пробовать, когда прежний хозяин уходит в тот же миг. Не настройка: за каждой неудачей стоит чей-то успех, и столько
/// подряд их не бывает.
const TRIES: usize = 100;

#[derive(Debug)]
pub struct FileLock {
    /// `None` — уже закрыт: дальше только уходят.
    file: Option<File>,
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
        at_sibling(path, |beside| Self::take_at(&beside, path))
    }

    /// Держит ли файл кто-нибудь прямо сейчас. Сам его не занимает и ничего рядом не заводит: нет соседнего файла — нет и хозяина. Не узнать — считают, что держит.
    pub fn is_taken(path: &Path) -> bool {
        let asked = at_sibling(path, |beside| match File::open(beside) {
            // После падения файл остаётся, но никого не держит.
            Ok(file) => Ok(matches!(
                file.try_lock_shared(),
                Err(TryLockError::WouldBlock)
            )),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) if error.kind() == ErrorKind::PermissionDenied => Ok(true),
            // Windows: файл замка кто-то открыл, никого к нему не пуская. `take` в таком случае отвечает «занято», и ответ тут тот же.
            Err(error) if is_being_removed(&error) => Ok(true),
            Err(error) => Err(NoLock::Unavailable(error)),
        });
        asked.unwrap_or(false)
    }

    /// То же под названным именем соседнего файла.
    fn take_at(beside: &Path, path: &Path) -> Result<Self, NoLock> {
        let mut refused = None;
        for _ in 0..TRIES {
            let (file, whose) = match open(beside, path) {
                Ok(Some(opened)) => opened,
                Ok(None) => continue,
                Err(why) if may_pass(&why) => {
                    refused = Some(why);
                    std::thread::yield_now();
                    continue;
                }
                Err(why) => return Err(why),
            };
            refused = None;
            let tried = file.try_lock();
            let lock = Self {
                file: Some(file),
                path: beside.to_owned(),
            };
            match tried {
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
        Err(refused.unwrap_or(NoLock::Taken))
    }

    /// Держит ли этот замок ещё кого-нибудь. Соседний файл могли убрать, например, уборщик или облачная папка: тогда следующий
    /// запрёт уже другой файл и о нас не узнает.
    pub fn is_held(&self) -> bool {
        let is_there = |file: &File| is_same_file(file, &self.path);
        self.file.as_ref().is_some_and(is_there)
    }

    /// Закрывает файл, не убирая его: он чужой.
    fn leave_alone(mut self) {
        self.path = PathBuf::new();
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        if self.path.as_os_str().is_empty() || !self.is_held() {
            return;
        }
        // Обычно убирают запертым: кто успел открыть этот же файл, увидит, что по имени его больше нет, и начнёт заново. Windows
        // открытого не отдаёт никому, и нам тоже: сначала закрывают. Успел открыть другой — файл уже его, и убрать его не дадут.
        if cfg!(windows) {
            self.file = None;
        }
        // Не убралось — не беда: пустой файл никого не держит.
        let _ = disk::remove_file(&self.path);
    }
}

/// Запирает соседний файл `.имя.lock` — начинается с точки, и в папке проекта его не видно. Укороченное имя идёт в дело,
/// только когда полное не приняла сама система: раз полный замок открылся, занят он или нет, другого не заводят.
fn at_sibling<T>(
    path: &Path,
    mut lock_at: impl FnMut(PathBuf) -> Result<T, NoLock>,
) -> Result<T, NoLock> {
    let name = path.file_name().unwrap_or_default();
    let told = atomic_file::with_sibling(name, ".", ".lock", |name| {
        match lock_at(path.with_file_name(name)) {
            // Только отказ самой системы и может оказаться отказом из-за длины.
            Err(NoLock::Unavailable(error)) => Err(error),
            told => Ok(told),
        }
    });
    told.unwrap_or_else(|error| Err(NoLock::Unavailable(error)))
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
    let options = kept_in_place(OpenOptions::new().read(true).write(true));
    match File::open_as(options.clone().create_new(true), Op::Create, path) {
        Ok(file) => {
            // Самого файла может ещё и не быть.
            if let Ok(film) = disk::metadata(film) {
                file_look::take_after(&file, &film);
            }
            return Ok(Some((file, Whose::Ours)));
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) if is_being_removed(&error) => return Ok(None),
        Err(error) => return Err(NoLock::Unavailable(error)),
    }
    let is_refused = |error: &io::Error| error.kind() == ErrorKind::PermissionDenied;
    let opened = match File::open_as(&options, Op::Read, path) {
        Err(error) if is_refused(&error) => File::open_as(
            &kept_in_place(OpenOptions::new().read(true)),
            Op::Read,
            path,
        )
        .map(|file| (file, Whose::ReadOnly)),
        opened => opened.map(|file| (file, Whose::Shared)),
    };
    match opened {
        Ok(opened) => Ok(Some(opened)),
        Err(error) if error.kind() == ErrorKind::NotFound || is_being_removed(&error) => Ok(None),
        Err(error) if is_refused(&error) => Err(NoLock::Unreadable),
        Err(error) => Err(NoLock::Unavailable(error)),
    }
}

/// Windows разрешает убрать открытый файл из-под имени, если открывший этого не запретил. Замок запрещает: иначе двое запрут два
/// разных файла под одним именем и оба сочтут себя хозяевами.
#[cfg(windows)]
fn kept_in_place(options: &mut OpenOptions) -> OpenOptions {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, без `FILE_SHARE_DELETE`.
    const READ_AND_WRITE: u32 = 1 | 2;
    options.share_mode(READ_AND_WRITE).clone()
}

#[cfg(not(windows))]
fn kept_in_place(options: &mut OpenOptions) -> OpenOptions {
    options.clone()
}

/// Файл убирают прямо сейчас: Windows в этот миг не открывает его тому, кто запрещает удаление (`ERROR_SHARING_VIOLATION`).
fn is_being_removed(error: &io::Error) -> bool {
    cfg!(windows) && error.raw_os_error() == Some(32)
}

/// Не пройдёт ли отказ сам. Имя файла, который убирают, Windows ещё мгновение помнит и отвечает «нет доступа», как и в папке без
/// права на запись. Различит их только время.
fn may_pass(why: &NoLock) -> bool {
    let is_refused = match why {
        NoLock::Unreadable => true,
        NoLock::Unavailable(error) => error.kind() == ErrorKind::PermissionDenied,
        NoLock::Taken => false,
    };
    cfg!(windows) && is_refused
}

#[cfg(unix)]
fn is_same_file(file: &File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let place =
        |known: io::Result<std::fs::Metadata>| known.ok().map(|known| (known.dev(), known.ino()));
    let own = place(file.metadata());
    own.is_some() && own == place(disk::metadata(path))
}

/// Здесь открытый файл из-под имени не уводят: см. [`kept_in_place`].
#[cfg(not(unix))]
fn is_same_file(_: &File, path: &Path) -> bool {
    disk::exists(path).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::fs;

    fn is_taken(path: &Path) -> bool {
        let is_told = FileLock::is_taken(path);
        let is_refused = matches!(FileLock::take(path), Err(NoLock::Taken));
        assert_eq!(is_told, is_refused, "ответ и отказ говорят одно");
        is_refused
    }

    /// Где лежит замок файла с обычным именем.
    fn beside(path: &Path) -> PathBuf {
        let name = path.file_name().unwrap().to_str().unwrap();
        path.with_file_name(format!(".{name}.lock"))
    }

    /// Подставной диск берёт полное имя замка, хотя оно длиннее 255 байт: так считает NTFS и под Linux. Замок занят — значит
    /// занят, и укороченного рядом не заводят.
    #[test]
    fn a_busy_whole_lock_is_not_walked_around() {
        let name = format!("{}.fcreator", "Д".repeat(123));
        let mut asked = Vec::new();
        let taken: Result<(), _> = at_sibling(Path::new(&name), |lock| {
            asked.push(lock);
            Err(NoLock::Taken)
        });
        assert!(matches!(taken, Err(NoLock::Taken)), "{taken:?}");
        assert_eq!(asked, [PathBuf::from(format!(".{name}.lock"))]);
    }

    /// Настоящий диск не берёт полного замка файла с самым длинным именем: запирают укороченным, и двоих всё равно не бывает.
    #[test]
    fn the_longest_name_is_locked() {
        let folder = TempDir::new("file-lock-long");
        let film = folder.path().join("x".repeat(atomic_file::LONGEST_NAME));
        let lock = FileLock::take(&film).unwrap();
        assert!(is_taken(&film));
        assert_eq!(folder.entries().len(), 1);
        drop(lock);
        assert!(folder.entries().is_empty(), "{:?}", folder.entries());
    }

    /// На диске без различия регистра имя, набранное другими буквами, — тот же файл, и замок у него обязан быть тот же, даже
    /// укороченный. Где регистр различают, два таких длинных файла делят один замок: лишнее «занято» это приемлемая цена.
    #[test]
    fn a_long_name_spelled_in_other_letters_has_the_same_lock() {
        let folder = TempDir::new("file-lock-case");
        let [one, other] = ["ф", "Ф"].map(|letter| {
            let name = format!("{}.fcreator", letter.repeat(123));
            folder.path().join(name)
        });
        let lock = FileLock::take(&one).unwrap();
        assert!(is_taken(&other));
        drop(lock);
        assert!(folder.entries().is_empty(), "{:?}", folder.entries());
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
    #[cfg(unix)]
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

    /// Из-под хозяина файл не убрать никому.
    #[cfg(windows)]
    #[test]
    fn a_held_lock_cannot_be_removed() {
        let folder = TempDir::new("file-lock-kept");
        let film = folder.file("film.fcreator");
        let lock = FileLock::take(&film).unwrap();
        assert!(fs::remove_file(beside(&film)).is_err());
        assert!(lock.is_held() && is_taken(&film));
        drop(lock);
        assert!(folder.entries().is_empty(), "{:?}", folder.entries());
    }

    /// Файл замка открыл чужой и никого к нему не пускает, как делают антивирус и копировщик. Не узнать, держат ли его, — не значит,
    /// что проект свободен.
    #[cfg(windows)]
    #[test]
    fn a_lock_file_shut_by_a_stranger_is_not_a_free_file() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let folder = TempDir::new("file-lock-shut");
        let film = folder.file("film.fcreator");
        fs::write(beside(&film), "").unwrap();
        let mut shut = OpenOptions::new();
        // Не делится ни чтением, ни записью, ни удалением.
        let _stranger = shut.read(true).share_mode(0).open(beside(&film)).unwrap();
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
        // Уходящему на Windows мог помешать тот, кто как раз заглянул в файл: тогда пустой файл остаётся и никого не держит.
        assert!(cfg!(windows) || folder.entries().is_empty());
        assert!(FileLock::take(&film).is_ok());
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
