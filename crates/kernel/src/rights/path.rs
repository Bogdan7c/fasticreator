//! Настоящий путь: куда на самом деле попадёт чтение или запись.
use crate::reasons;
use protocol::{Refusal, RefusalCode};
use std::{
    fmt, io,
    path::{Component, Path, PathBuf},
};

/// Файловая система глазами проверки прав. Её спрашивают до замка ядра.
pub trait Files: Send + Sync {
    /// Путь после раскрытия всех ссылок и «..». `NotFound` — там ничего нет.
    fn real_path(&self, path: &Path) -> io::Result<PathBuf>;

    /// Ссылка ли это сама по себе, куда бы она ни вела. `NotFound` — там нет даже ссылки.
    fn is_link(&self, path: &Path) -> io::Result<bool>;
}

/// Диск этого компьютера.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiskFiles;

impl Files for DiskFiles {
    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        Ok(path.symlink_metadata()?.is_symlink())
    }
}

/// Путь, с которого сняты ссылки. Другого в проверку прав не передать.
///
/// Открывать надо именно его, а не то, что прислал клиент: иначе между проверкой и открытием ссылку можно
/// подменить.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RealPath(PathBuf);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathProblem {
    NotAbsolute,
    /// Ссылка в никуда. Запись через неё создала бы файл там, куда она ведёт.
    BrokenLink(PathBuf),
    Unreadable {
        at: PathBuf,
        why: io::ErrorKind,
    },
}

impl fmt::Display for PathProblem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAbsolute => out.write_str("the path is not absolute"),
            Self::BrokenLink(link) => write!(out, "{} is a broken link", link.display()),
            Self::Unreadable { at, why } => write!(out, "{}: {why}", at.display()),
        }
    }
}

impl std::error::Error for PathProblem {}

impl PathProblem {
    pub fn refusal(&self) -> Refusal {
        let reason = match self {
            Self::NotAbsolute => reasons::PATH_NOT_ABSOLUTE,
            Self::BrokenLink(_) => reasons::PATH_BROKEN_LINK,
            Self::Unreadable { .. } => reasons::PATH_UNREADABLE,
        };
        Refusal::new(RefusalCode::Forbidden).because(reason)
    }

    /// Где именно беда. Ссылок до этого места уже нет, поэтому право на него сверяют, как на любой файл: кому туда нельзя, тот
    /// не узнает и о беде. `None` — плох сам путь, диска о нём не спрашивали.
    pub(crate) fn place(&self) -> Option<RealPath> {
        match self {
            Self::NotAbsolute => None,
            Self::BrokenLink(at) | Self::Unreadable { at, .. } => Some(RealPath(at.clone())),
        }
    }

    fn unreadable(at: &Path, error: &io::Error) -> Self {
        Self::Unreadable {
            at: at.to_path_buf(),
            why: error.kind(),
        }
    }
}

impl RealPath {
    /// Файла может ещё не быть: тогда настоящим берётся ближайший существующий родитель, а остаток пути
    /// дописывается к нему.
    pub fn find(files: &dyn Files, path: &Path) -> Result<Self, PathProblem> {
        if !path.is_absolute() {
            return Err(PathProblem::NotAbsolute);
        }
        match files.real_path(path) {
            Ok(real) => Ok(Self(real)),
            // Идут по частям и тогда, когда путь не прочитался: так видно, на каком именно месте.
            Err(_) => Self::find_by_parts(files, path),
        }
    }

    fn find_by_parts(files: &dyn Files, path: &Path) -> Result<Self, PathProblem> {
        let mut found = PathBuf::new();
        // Сколько последних частей `found` ещё не существует: внутри них ссылок быть не может.
        let mut missing = 0_usize;
        for part in path.components() {
            match part {
                Component::Prefix(_) => found.push(part),
                Component::RootDir => {
                    found.push(part);
                    // У корня тоже есть настоящая запись: Windows зовёт `E:\` как `\\?\E:\`. Без неё файл, которого ещё нет прямо
                    // в корне диска, не попал бы ни в одну разрешённую папку. Не прочитался — о беде скажет следующая часть.
                    if let Ok(real) = files.real_path(&found) {
                        found = real;
                    }
                }
                Component::CurDir => {}
                // `found` уже без ссылок, поэтому его родитель — настоящий.
                Component::ParentDir => {
                    found.pop();
                    missing = missing.saturating_sub(1);
                }
                Component::Normal(name) => {
                    found.push(name);
                    if missing > 0 {
                        missing += 1;
                        continue;
                    }
                    match files.real_path(&found) {
                        Ok(real) => found = real,
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            refuse_broken_link(files, &found)?;
                            missing = 1;
                        }
                        Err(error) => return Err(PathProblem::unreadable(&found, &error)),
                    }
                }
            }
        }
        Ok(Self(found))
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// Сама папка тоже внутри себя. Сравниваются целые части пути: `/films-old` не внутри `/films`.
    pub fn is_inside(&self, folder: &Self) -> bool {
        self.0.starts_with(&folder.0)
    }
}

fn refuse_broken_link(files: &dyn Files, path: &Path) -> Result<(), PathProblem> {
    match files.is_link(path) {
        Ok(true) => Err(PathProblem::BrokenLink(path.to_path_buf())),
        Ok(false) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(PathProblem::unreadable(path, &error)),
    }
}
