//! Личный файл пользователя рядом с настройками: стили титров, наборы настроек эффектов.
//!
//! Файл, который не удалось прочитать, никогда не перезаписывается: в нём могут быть чужие труды.
use crate::atomic_file;
use serde::{Serialize, de::DeserializeOwned};
use std::{io::ErrorKind, path::PathBuf};

/// Почему личная вещь не сохранилась.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeepError {
    NoName,
    /// Прежний файл не прочитан: запись поверх него стёрла бы всё, что в нём было.
    Unreadable(PathBuf),
    NotWritten(String),
}

#[derive(Debug, Clone, Default)]
pub struct PersonalFile {
    /// `None` — хранить негде: всё живёт до закрытия окна.
    path: Option<PathBuf>,
    unreadable: bool,
}

impl PersonalFile {
    /// Читает файл. `None` — его ещё нет или прочитать его нельзя. `parse` проверяет смысл.
    pub fn open<F: DeserializeOwned, T>(
        folder: Option<PathBuf>,
        name: &str,
        parse: impl FnOnce(F) -> Result<T, String>,
    ) -> (Self, Option<T>) {
        let path = folder.map(|folder| folder.join(name));
        let read = path
            .as_ref()
            .map_or(Ok(None), |path| match std::fs::read(path) {
                Ok(bytes) => serde_json::from_slice(&bytes)
                    .map_err(|error| error.to_string())
                    .and_then(parse)
                    .map(Some),
                // Ещё ничего не сохраняли.
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            });
        let unreadable = read.is_err();
        let content = read.unwrap_or_else(|error| {
            eprintln!("{name}: {error}");
            None
        });
        (Self { path, unreadable }, content)
    }

    pub fn write(&self, content: &impl Serialize) -> Result<(), KeepError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if self.unreadable {
            return Err(KeepError::Unreadable(path.clone()));
        }
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let bytes = serde_json::to_vec_pretty(content)?;
                atomic_file::replace(path, &bytes)
            });
        written
            .map(drop)
            .map_err(|error| KeepError::NotWritten(error.to_string()))
    }
}
