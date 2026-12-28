//! Локальный канал: строки от программ этого же пользователя на этом же компьютере. Чужому пользователю хода сюда нет, об этом
//! заботится система, а какая именно из своих программ пришла, решает секрет.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `unix` | Сокет в личной папке |
//! | `windows` | Именованный канал с правами только хозяину; в личной папке лежит файл с его именем |
//! | `elsewhere` | Системы, где канала нет: программа говорит об этом |
//! | `seating` | Место и разговор для пришедшего, одни на все системы |
#[cfg(any(unix, windows))]
mod seating;

#[cfg(not(any(unix, windows)))]
#[path = "elsewhere.rs"]
mod system;
#[cfg(unix)]
#[path = "unix.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use system::LocalDoor;
pub(crate) use system::open;

use std::path::PathBuf;

/// Где лежит файл, по которому канал находят. Папка обязана быть личной; если её нет, она появится.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPlace {
    pub folder: PathBuf,
    pub name: String,
}

impl LocalPlace {
    /// Чем кончается имя такого файла: по нему редактор находят чужие программы.
    pub const EXTENSION: &str = system::EXTENSION;
}
