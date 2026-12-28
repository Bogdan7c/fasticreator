//! Локальный канал: файл в личной папке, по которому находят открытый редактор. В Unix это сам сокет, в Windows — файл с именем
//! канала; разговор за ними один и тот же.
#[cfg(not(any(unix, windows)))]
#[path = "elsewhere.rs"]
mod system;
#[cfg(unix)]
#[path = "unix.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

use super::{Dial, Line};
use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Имя папки и конец имени файла — часть договора с редактором, а не настройка.
const FOLDER: &str = "fasticreator";

/// Адрес открытого редактора: путь, который показывает его окно и печатает служба.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local(PathBuf);

impl Local {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Папка, по которой редакторы обычно находят: личная папка запуска, а где её нет — личная временная. В Windows — личная
    /// папка программ этого компьютера.
    pub fn usual_folder() -> Option<PathBuf> {
        let named = |name: &&str| std::env::var_os(name).filter(|folder| !folder.is_empty());
        let personal = system::PERSONAL_FOLDERS.iter().find_map(named)?;
        Some(PathBuf::from(personal).join(FOLDER))
    }

    /// Редакторы, в которые сейчас можно постучаться: недавно открытые — первыми.
    pub fn running_in(folder: &Path) -> io::Result<Vec<Self>> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let is_ours = path.extension().is_some_and(|end| end == system::EXTENSION);
            // Упавшая программа оставляет файл, за которым никого нет.
            if is_ours && system::is_live(&path) {
                let since = entry.metadata().and_then(|known| known.modified());
                found.push((since.unwrap_or(SystemTime::UNIX_EPOCH), Self(path)));
            }
        }
        found.sort_by(|(one, _), (other, _)| other.cmp(one));
        Ok(found.into_iter().map(|(_, local)| local).collect())
    }

    /// Последний открытый редактор.
    pub fn newest() -> io::Result<Self> {
        let folder = Self::usual_folder().ok_or(ErrorKind::NotFound)?;
        let mut running = Self::running_in(&folder)?.into_iter();
        running.next().ok_or_else(|| {
            let folder = folder.display();
            io::Error::new(
                ErrorKind::NotFound,
                format!(
                    "no open editor lets programs in: {folder} has no live {}",
                    system::WHAT
                ),
            )
        })
    }
}

impl Dial for Local {
    fn dial(&self) -> io::Result<Line> {
        system::dial(&self.0)
    }
}
