//! Локальный канал: сокет Unix, который редактор держит в личной папке.
use super::{Dial, Hangup, Line, over_bytes};
use std::{
    io::{self, ErrorKind},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Имя папки и конец имени сокета — часть договора с редактором, а не настройка.
const FOLDER: &str = "fasticreator";
const EXTENSION: &str = "sock";

/// Сокет открытого редактора.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local(PathBuf);

impl Local {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Папка, где редактор обычно держит свои сокеты: личная папка запуска, а где её нет — личная временная.
    pub fn usual_folder() -> Option<PathBuf> {
        let named = |name: &str| std::env::var_os(name).filter(|folder| !folder.is_empty());
        let personal = named("XDG_RUNTIME_DIR").or_else(|| named("TMPDIR"))?;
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
            let is_socket = path.extension().is_some_and(|end| end == EXTENSION);
            // Упавшая программа оставляет сокет, за которым никого нет.
            if is_socket && UnixStream::connect(&path).is_ok() {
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
                format!("no open editor lets programs in: {folder} has no live socket"),
            )
        })
    }
}

impl Dial for Local {
    fn dial(&self) -> io::Result<Line> {
        let socket = UnixStream::connect(&self.0)?;
        let writing = socket.try_clone()?;
        let hangup = Socket(socket.try_clone()?);
        Ok(over_bytes(socket, writing, hangup))
    }
}

struct Socket(UnixStream);

impl Hangup for Socket {
    fn hang_up(&self) {
        // Отказ значит, что связи уже нет.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
