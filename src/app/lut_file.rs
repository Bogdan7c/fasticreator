//! Чтение таблицы цвета с диска. Дальше она живёт в документе, и файл больше не нужен.
use color::{Lut, LutError};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Почему таблица не попала в проект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LutFileError {
    Unreadable { path: PathBuf, kind: io::ErrorKind },
    Unusable { path: PathBuf, reason: LutError },
}

pub(super) fn read_lut(path: &Path) -> Result<Arc<Lut>, LutFileError> {
    let bytes = std::fs::read(path).map_err(|error| LutFileError::Unreadable {
        path: path.to_owned(),
        kind: error.kind(),
    })?;
    // Название таблицы бывает в старой кодировке: на сами числа это не влияет.
    let text = String::from_utf8_lossy(&bytes);
    let name = path.file_stem().unwrap_or(path.as_os_str());
    let lut = Lut::from_cube_file(name.to_string_lossy().into_owned(), &text);
    lut.map(Arc::new).map_err(|reason| LutFileError::Unusable {
        path: path.to_owned(),
        reason,
    })
}
