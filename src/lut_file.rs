//! Чтение таблицы цвета с диска. Дальше она живёт в документе, и файл больше не нужен.
use color::{Lut, LutError};
use std::{
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Самая большая таблица с запасом занимает десятки мегабайт. Папка читается сама, без щелчка, и
/// случайный огромный файл не должен съесть память.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Почему таблица не попала в проект.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LutFileError {
    Unreadable { path: PathBuf, kind: io::ErrorKind },
    Unusable { path: PathBuf, reason: LutError },
}

pub(crate) fn read_lut(path: &Path) -> Result<Arc<Lut>, LutFileError> {
    let bytes = read_bytes(path).map_err(|error| LutFileError::Unreadable {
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

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // Лишний байт отличает файл ровно в предел от того, который не поместился.
    let mut file = File::open(path)?.take(MAX_FILE_BYTES + 1);
    file.read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}
