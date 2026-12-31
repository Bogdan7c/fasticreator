//! Файл, который не должен прочитать никто, кроме владельца: права и отпечатки секретов.
//!
//! Обычная безопасная замена ([`atomic_file`](crate::atomic_file)) заводит временный файл с обычными правами, и до
//! переименования его видели бы все. Здесь он закрыт с самого рождения.
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

/// Читает файл. `None` — его ещё нет. Файл, который могли поменять другие, не читают: в нём лежат чужие права.
pub(super) fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => {
            check_owner(path)?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Заменяет файл целиком: читатель видит либо прежний, либо новый. Зовётся только со своей очередью ([`Turn`]).
pub(super) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    remove_leftovers(path)?;
    let temporary = temporary_name(path);
    let written = write_private(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // Главная причина уже есть; остатка могло и не быть.
        let _ = fs::remove_file(&temporary);
    }
    written?;
    sync_folder(path)
}

/// Убирает временные файлы оборванных записей этого списка. Очередь держит пишущий, поэтому чужой недописанный среди них
/// быть не может.
fn remove_leftovers(path: &Path) -> io::Result<()> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(());
    };
    let start = format!("{}.", name.to_string_lossy());
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let found = entry.file_name();
        let found = found.to_string_lossy();
        // Только точный вид своего временного имени: чужая копия рядом с похожим именем не наша.
        if found.strip_prefix(&start).is_some_and(is_own_temporary) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Хвост имени, которое даёт [`temporary_name`]: `<процесс>.<номер>.tmp`.
fn is_own_temporary(tail: &str) -> bool {
    let parts = tail
        .strip_suffix(".tmp")
        .and_then(|numbers| numbers.split_once('.'));
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|sign| sign.is_ascii_digit());
    parts.is_some_and(|(process, number)| is_number(process) && is_number(number))
}

/// Имя нового файла держит папка: без этого после отключения питания на месте списка мог остаться прежний, с правами,
/// которые владелец уже отобрал.
#[cfg(unix)]
fn sync_folder(path: &Path) -> io::Result<()> {
    path.parent()
        .map_or(Ok(()), |folder| File::open(folder)?.sync_all())
}

/// На Windows папку так не открыть; там переименование записывает в журнал сама файловая система.
#[cfg(not(unix))]
fn sync_folder(_: &Path) -> io::Result<()> {
    Ok(())
}

/// Сколько ждать другую программу. Не настройка: замок держат, пока пишут один маленький файл, а дольше человек решил бы, что
/// окно зависло.
const OTHERS_FINISH_WITHIN: Duration = Duration::from_secs(3);

/// Как часто пробовать снова: системный замок с крайним сроком ждать не умеет.
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// Право менять файл, пока оно живо, — одно на все программы этого компьютера. Замок висит на соседнем пустом файле: сам список
/// при записи заменяют, и замок остался бы на прежнем. Соседний не убирают никогда, иначе двое заперли бы разные файлы.
pub(super) struct Turn(#[expect(dead_code, reason = "закрытый файл отпускает замок")] File);

impl Turn {
    pub fn wait(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(options, OWNER_ONLY);
        let lock = options.open(path.with_extension("lock"))?;
        let until = Instant::now() + OTHERS_FINISH_WITHIN;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Self(lock)),
                // Эта папка замков не знает вовсе. Отказать значило бы не завести здесь коннектора никогда.
                Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => {
                    return Ok(Self(lock));
                }
                Err(TryLockError::Error(error)) => return Err(error),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(TRIES_EVERY);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        ErrorKind::TimedOut,
                        "another program is changing it right now, try again",
                    ));
                }
            }
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    let options = options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, OWNER_ONLY);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(unix)]
const OWNER_ONLY: u32 = 0o600;

/// Читать мог и другой: в файле лишь отпечатки, и права ему просто сужают. А писать — нет.
#[cfg(unix)]
fn check_owner(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let mode = fs::metadata(path)?.mode() & 0o777;
    if mode & 0o022 != 0 {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "other users can change this file",
        ));
    }
    if mode != OWNER_ONLY {
        fs::set_permissions(path, fs::Permissions::from_mode(OWNER_ONLY))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_owner(_: &Path) -> io::Result<()> {
    Ok(())
}

fn temporary_name(path: &Path) -> std::path::PathBuf {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let number = NUMBER.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.{number}.tmp", std::process::id()));
    path.with_file_name(name)
}
