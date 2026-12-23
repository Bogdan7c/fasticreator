//! Ошибки движка. Причина от FFmpeg сохраняется словами: её показывает интерфейс.
use std::path::{Path, PathBuf};

/// Вид потока, которого не хватило в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("файл не найден: {0}")]
    SourceMissing(PathBuf),
    #[error("не удалось открыть {path}: {reason}")]
    Open { path: PathBuf, reason: String },
    #[error("в файле {path} нет нужного потока: {kind:?}")]
    NoStream { path: PathBuf, kind: StreamKind },
    #[error("ошибка декодирования {path}: {reason}")]
    Decode { path: PathBuf, reason: String },
    #[error("ошибка фильтра {filter}: {reason}")]
    Filter { filter: String, reason: String },
    #[error("ошибка кодирования: {0}")]
    Encode(String),
    #[error("не удалось записать {path}: {reason}")]
    Output { path: PathBuf, reason: String },
    #[error("видеокарта: {0}")]
    Gpu(String),
    /// Виноват код эффекта, а не видеокарта. `file` — эффект и его файл.
    #[error("ошибка шейдера {file}: {fault}")]
    Shader {
        file: String,
        fault: gpu::ShaderFault,
    },
    #[error("нейросеть: {0}")]
    Neural(String),
    #[error("звуковое устройство: {0}")]
    AudioDevice(String),
    #[error("микрофон: {0}")]
    Microphone(String),
    #[error("недопустимые параметры: {0}")]
    InvalidRequest(String),
    /// В рамке нет узора, который можно узнать в другом кадре.
    #[error("на предмете не за что зацепиться")]
    NothingToTrack,
    /// Экран, который сам показывает картинку, неотличим от закрытого рукой.
    #[error("поверхность меняется сама, и закрытое на ней не узнать")]
    SurfaceChanges,
    /// Работу остановил пользователь: это не сбой.
    #[error("работа отменена")]
    Cancelled,
}

impl EngineError {
    /// Отсутствие файла отделяем от повреждённого содержимого: пользователь чинит их по-разному.
    pub(crate) fn open(path: &Path, reason: impl std::fmt::Display) -> Self {
        if path.exists() {
            Self::Open {
                path: path.to_owned(),
                reason: reason.to_string(),
            }
        } else {
            Self::SourceMissing(path.to_owned())
        }
    }

    pub(crate) fn decode(path: &Path, reason: impl std::fmt::Display) -> Self {
        Self::Decode {
            path: path.to_owned(),
            reason: reason.to_string(),
        }
    }

    pub(crate) fn filter(filter: &str, reason: impl std::fmt::Display) -> Self {
        Self::Filter {
            filter: filter.to_owned(),
            reason: reason.to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

impl From<gpu::GpuError> for EngineError {
    fn from(error: gpu::GpuError) -> Self {
        match error {
            gpu::GpuError::Shader { label, fault } => Self::Shader { file: label, fault },
            other => Self::Gpu(other.to_string()),
        }
    }
}

impl From<neural::NeuralError> for EngineError {
    fn from(error: neural::NeuralError) -> Self {
        Self::Neural(error.to_string())
    }
}
