//! Дошёл ли файл до диска: и содержимое, и само имя. Без этого после обрыва питания под тем же именем может оказаться прежний файл, хотя новый уже дописан.
//!
//! Имя хранит папка, и сбрасывают её отдельно. Умеют это не все: многие сетевые и съёмные диски отвечают «так не умею», а Windows не даёт этого вовсе — там за переезд отвечает сама
//! файловая система. Это не беда: остаётся верить сброшенному файлу, который по своему имени и читается. А настоящая ошибка диска — беда, и называется она так же.
use crate::disk;
use std::{
    fmt,
    io::{self, ErrorKind},
    path::Path,
};

/// Файл уже стоит на своём месте, а дошло ли его имя до диска, тот не подтвердил.
#[derive(Debug)]
struct Unconfirmed(io::Error);

impl fmt::Display for Unconfirmed {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "the file is in place, but the disk did not confirm it: {}",
            self.0
        )
    }
}

impl std::error::Error for Unconfirmed {}

/// Лежит ли файл на месте, несмотря на эту ошибку: сорвалось только подтверждение диска.
pub fn is_unconfirmed(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<Unconfirmed>())
}

/// Подтверждает, что файл, который лежит здесь сейчас, переживёт обрыв питания. Ошибка — подтверждения нет.
pub fn reaches_the_disk(path: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    let file = disk::File::open(path)?;
    // Без права писать Windows содержимого не сбросит.
    #[cfg(windows)]
    let file = {
        let mut for_writing = std::fs::OpenOptions::new();
        for_writing.write(true);
        disk::File::open_as(&for_writing, disk::Op::Read, path)?
    };
    file.sync_all()?;
    folder_remembers(path)
}

/// Сбрасывает папку, в которой только что сменился файл.
pub(super) fn folder_remembers(path: &Path) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let folder = folder.unwrap_or(Path::new("."));
    let synced = sync_folder(folder);
    #[cfg(test)]
    super::tests::SYNCED.with_borrow_mut(|all| all.push((folder.to_owned(), synced.is_ok())));
    match synced {
        Err(error) if !cannot_be_asked(&error) => {
            Err(io::Error::new(error.kind(), Unconfirmed(error)))
        }
        Ok(()) | Err(_) => Ok(()),
    }
}

#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    faults::meet(folder)?;
    disk::File::open(folder).and_then(|folder| folder.sync_all())
}

#[cfg(not(unix))]
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    faults::meet(folder)?;
    let _ = disk::exists(folder);
    Ok(())
}

/// Папку сбросить нельзя вовсе: файловая система этого не умеет или открыть папку нам не дают. О самом файле это не говорит ничего плохого. Всякий другой отказ — ошибка диска:
/// незнакомый за «не умеет» не принимают.
fn cannot_be_asked(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Unsupported | ErrorKind::InvalidInput | ErrorKind::PermissionDenied
    )
}

/// Папки, которые сбросить не выйдет: проверкам.
#[cfg(any(test, feature = "test-support"))]
pub mod faults {
    use std::{
        io::{self, ErrorKind},
        path::{Path, PathBuf},
        sync::{Mutex, MutexGuard, PoisonError},
    };

    static FAULTS: Mutex<Vec<(PathBuf, ErrorKind)>> = Mutex::new(Vec::new());

    fn all() -> MutexGuard<'static, Vec<(PathBuf, ErrorKind)>> {
        FAULTS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Пока это живо, сбросить папку нельзя.
    #[derive(Debug)]
    pub struct Fault(PathBuf);

    /// С этого мига сброс папки кончается так.
    pub fn folder_fails(folder: &Path, kind: ErrorKind) -> Fault {
        all().push((folder.to_owned(), kind));
        Fault(folder.to_owned())
    }

    impl Drop for Fault {
        fn drop(&mut self) {
            all().retain(|(folder, _)| *folder != self.0);
        }
    }

    pub(super) fn meet(folder: &Path) -> io::Result<()> {
        let faults = all();
        let met = faults.iter().find(|(broken, _)| broken == folder);
        met.map_or(Ok(()), |(_, kind)| Err((*kind).into()))
    }
}
