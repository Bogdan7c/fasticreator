//! Единственная дверь к диску для всего, от чего зависит работа человека: файла проекта, страховочных копий, замков и записок о них.
//!
//! Имена здесь те же, что у `std::fs`, и делают они ровно то же. Смысл двери в другом: каждое обращение к диску проходит одно место ([`touch`]), и проверки считают их все, а потом
//! по одному ломают. Сбой единственного обращения и остановка между двумя — ровно то, чего не видно чтением кода. Поэтому мимо двери к диску не ходят (правило `disk`
//! архитектурных проверок): обращения, которого проверка не видит, она и не сломает.
use std::{
    fs,
    io::{self, Read, Write},
    ops::Deref,
    path::{Path, PathBuf},
};

pub use std::fs::{Metadata, TryLockError};

/// Чего хотят от диска.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Op {
    /// Взглянуть: есть ли, какой он, куда ведёт имя.
    Look,
    /// Перечислить папку.
    List,
    Read,
    Create,
    Write,
    /// Дождаться, пока содержимое файла или имена в папке окажутся на диске.
    Sync,
    Rename,
    Remove,
    MakeFolder,
    /// Спросить систему о самом диске.
    AskDisk,
}

impl Op {
    /// Станет ли на диске после этого не то, что было. Сброс считается: после него написанное переживёт обрыв питания.
    pub const fn changes_the_disk(self) -> bool {
        match self {
            Self::Create
            | Self::Write
            | Self::Sync
            | Self::Rename
            | Self::Remove
            | Self::MakeFolder => true,
            Self::Look | Self::List | Self::Read | Self::AskDisk => false,
        }
    }
}

/// Одно обращение к диску.
#[derive(Debug, Clone, Copy)]
pub struct Touch<'a> {
    pub op: Op,
    pub path: &'a Path,
    /// Откуда переезжает файл. Только у [`Op::Rename`].
    pub from: Option<&'a Path>,
}

/// Обращение к диску, которого нет среди готовых ниже. `act` — само дело.
pub fn touch<T>(op: Op, path: &Path, act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    passes(
        Touch {
            op,
            path,
            from: None,
        },
        act,
    )
}

/// То же, а файл при этом переезжает из `from`.
pub fn touch_moving<T>(
    (from, path): (&Path, &Path),
    act: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    passes(
        Touch {
            op: Op::Rename,
            path,
            from: Some(from),
        },
        act,
    )
}

#[cfg(not(any(test, feature = "test-support")))]
fn passes<T>(_: Touch<'_>, act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    act()
}

#[cfg(any(test, feature = "test-support"))]
use watched::passes;

pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    touch(Op::Read, path, || fs::read(path))
}

pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = path.as_ref();
    touch(Op::Look, path, || fs::metadata(path))
}

/// То же о самой ссылке, а не о том, куда она ведёт.
pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = path.as_ref();
    touch(Op::Look, path, || fs::symlink_metadata(path))
}

pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let path = path.as_ref();
    touch(Op::Look, path, || fs::canonicalize(path))
}

/// Лежит ли там что-нибудь. Ошибка — не узнать, и это не «нет».
pub fn exists(path: impl AsRef<Path>) -> io::Result<bool> {
    let path = path.as_ref();
    touch(Op::Look, path, || fs::exists(path))
}

pub fn read_dir(path: impl AsRef<Path>) -> io::Result<fs::ReadDir> {
    let path = path.as_ref();
    touch(Op::List, path, || fs::read_dir(path))
}

pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    touch(Op::MakeFolder, path, || fs::create_dir_all(path))
}

pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    touch_moving((from, to), || fs::rename(from, to))
}

pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    touch(Op::Remove, path, || fs::remove_file(path))
}

/// Открытый файл, который помнит своё имя: чтение, запись и сброс на диск — тоже обращения к нему.
#[derive(Debug)]
pub struct File {
    file: fs::File,
    path: PathBuf,
}

impl File {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        Self::opened(Op::Read, path, || fs::File::open(path))
    }

    /// Заводит новый. Занято — `AlreadyExists`.
    pub fn create_new(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        Self::opened(Op::Create, path, || fs::File::create_new(path))
    }

    /// Открывает так, как велят `options`.
    pub fn open_as(options: &fs::OpenOptions, op: Op, path: &Path) -> io::Result<Self> {
        Self::opened(op, path, || options.open(path))
    }

    fn opened(
        op: Op,
        path: &Path,
        open: impl FnOnce() -> io::Result<fs::File>,
    ) -> io::Result<Self> {
        let file = touch(op, path, open)?;
        let path = path.to_owned();
        Ok(Self { file, path })
    }

    pub fn sync_all(&self) -> io::Result<()> {
        touch(Op::Sync, &self.path, || self.file.sync_all())
    }

    pub fn metadata(&self) -> io::Result<Metadata> {
        touch(Op::Look, &self.path, || self.file.metadata())
    }

    pub fn into_inner(self) -> fs::File {
        self.file
    }

    /// Пишет всё сразу: для диска это одно дело.
    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let Self { file, path } = self;
        touch(Op::Write, path, || file.write_all(bytes))
    }
}

/// Читают кусками, и столько обращений ничего не добавляют: прочтётся ли файл, решилось, когда его открыли.
impl Read for File {
    fn read(&mut self, piece: &mut [u8]) -> io::Result<usize> {
        self.file.read(piece)
    }
}

impl Deref for File {
    type Target = fs::File;

    fn deref(&self) -> &fs::File {
        &self.file
    }
}

/// Сторож у двери: он видит каждое обращение к диску под своей папкой и вправе его не пустить. Только для проверок.
#[cfg(any(test, feature = "test-support"))]
pub mod watched {
    use super::Touch;
    use std::{
        cell::Cell,
        io,
        path::{Path, PathBuf},
        sync::{
            Arc, PoisonError, RwLock,
            atomic::{AtomicU64, Ordering},
        },
    };

    pub trait Watches: Send + Sync {
        /// Сейчас обратятся к диску. Ошибка — не обратятся, и получит её тот, кто просил.
        fn before(&self, touch: &Touch<'_>) -> io::Result<()>;

        /// Обратились. `done` — вышло ли. Ошибка — просивший узнает её вместо ответа диска.
        fn after(&self, touch: &Touch<'_>, done: Result<(), &io::Error>) -> io::Result<()>;
    }

    type All = Vec<(PathBuf, Arc<dyn Watches>)>;

    static ALL: RwLock<All> = RwLock::new(Vec::new());

    thread_local! {
        /// Смотрит ли этот поток мимо сторожа.
        static IS_ASIDE: Cell<bool> = const { Cell::new(false) };
    }

    /// Смотрит на диск глазами самой проверки: сторож этого не видит и не ломает.
    pub fn unwatched<T>(look: impl FnOnce() -> T) -> T {
        IS_ASIDE.set(true);
        let seen = look();
        IS_ASIDE.set(false);
        seen
    }

    /// Пока это живо, сторож на месте.
    #[derive(Debug)]
    pub struct Watched(PathBuf);

    /// Ставит сторожа над папкой.
    pub fn watch(folder: &Path, by: Arc<dyn Watches>) -> Watched {
        let mut all = ALL.write().unwrap_or_else(PoisonError::into_inner);
        all.push((folder.to_owned(), by));
        Watched(folder.to_owned())
    }

    impl Drop for Watched {
        fn drop(&mut self) {
            let mut all = ALL.write().unwrap_or_else(PoisonError::into_inner);
            let own = |(folder, _): &mut (PathBuf, _)| *folder == self.0;
            let gone: Vec<_> = all.extract_if(.., own).collect();
            // Сторож мог держать и то, что само пойдёт к диску, когда его отпустят: под замком этого не дождаться.
            drop(all);
            drop(gone);
        }
    }

    static ERRANDS: AtomicU64 = AtomicU64::new(1);

    thread_local! {
        static ERRAND: Cell<u64> = const { Cell::new(0) };
    }

    /// Чьё это дело. У каждого потока оно своё, пока он не взялся за чужое ([`belongs_to`]).
    pub fn errand() -> u64 {
        if ERRAND.get() == 0 {
            ERRAND.set(ERRANDS.fetch_add(1, Ordering::Relaxed));
        }
        ERRAND.get()
    }

    /// Дальше этот поток делает часть того самого дела: его ждёт тот, кто поручил.
    pub fn belongs_to(errand: u64) {
        ERRAND.set(errand);
    }

    static ANOTHER_DISK: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

    /// Пока это живо, папка будто бы на другом диске: на месте отключённого осталась пустая точка подключения.
    #[derive(Debug)]
    pub struct AnotherDisk(PathBuf);

    pub fn pretend_another_disk(folder: &Path) -> AnotherDisk {
        let mut all = ANOTHER_DISK.write().unwrap_or_else(PoisonError::into_inner);
        all.push(folder.to_owned());
        AnotherDisk(folder.to_owned())
    }

    impl Drop for AnotherDisk {
        fn drop(&mut self) {
            let mut all = ANOTHER_DISK.write().unwrap_or_else(PoisonError::into_inner);
            all.retain(|folder| *folder != self.0);
        }
    }

    /// Говорят ли, что эта папка теперь на другом диске.
    pub fn is_on_another_disk(folder: &Path) -> bool {
        let all = ANOTHER_DISK.read().unwrap_or_else(PoisonError::into_inner);
        all.iter().any(|other| other == folder)
    }

    pub(super) fn passes<T>(
        touch: Touch<'_>,
        act: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let guard = {
            let all = ALL.read().unwrap_or_else(PoisonError::into_inner);
            let found = all
                .iter()
                .find(|(folder, _)| touch.path.starts_with(folder));
            let found = found.filter(|_| !IS_ASIDE.get());
            found.map(|(_, guard)| guard.clone())
        };
        let Some(guard) = guard else {
            return act();
        };
        guard.before(&touch)?;
        let done = act();
        guard.after(&touch, done.as_ref().map(|_| ()))?;
        done
    }
}

#[cfg(test)]
mod tests {
    use super::{watched::*, *};
    use crate::test_support::TempDir;
    use std::sync::Arc;

    /// Не пускает к диску, а когда его отпускают, сам туда заглядывает.
    struct Refuses {
        looks_at: PathBuf,
    }

    impl Watches for Refuses {
        fn before(&self, _: &Touch<'_>) -> io::Result<()> {
            Err(io::ErrorKind::Other.into())
        }
        fn after(&self, _: &Touch<'_>, _: Result<(), &io::Error>) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Refuses {
        fn drop(&mut self) {
            assert!(!exists(&self.looks_at).unwrap());
        }
    }

    #[test]
    fn a_guard_stands_over_its_folder_until_it_is_let_go() {
        let (folder, other) = (TempDir::new("disk-guard"), TempDir::new("disk-other"));
        let (inside, beside) = (folder.file("film"), other.file("film"));
        let refuses = Refuses {
            looks_at: inside.clone(),
        };
        let guard = watch(folder.path(), Arc::new(refuses));
        let lay = |at: &Path| File::create_new(at).and_then(|mut film| film.write_all(b"film"));
        assert!(lay(&inside).is_err(), "сторожа обошли");
        lay(&beside).unwrap();
        assert!(!unwatched(|| exists(&inside)).unwrap());
        drop(guard);
        lay(&inside).unwrap();
        assert_eq!(read(&inside).unwrap(), b"film");
    }
}
