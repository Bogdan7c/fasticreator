//! Что может помешать модели оказаться на диске.
use std::{io, path::PathBuf};

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// Сервер недоступен, хотя программа пробовала несколько раз. Скачанное не пропало.
    #[error("загрузка {file}: {reason}")]
    Network { file: String, reason: String },
    /// Сумма не сошлась: файл подменён или испорчен. Он удалён.
    #[error("файл {0} пришёл испорченным")]
    Damaged(String),
    #[error("на диске {free} байт, а нужно {needed}")]
    NoSpace { needed: u64, free: u64 },
    /// Эту модель сейчас скачивает другое окно программы.
    #[error("модель уже скачивается")]
    Busy,
    #[error("{path}: {source}")]
    Disk { path: PathBuf, source: io::Error },
}
