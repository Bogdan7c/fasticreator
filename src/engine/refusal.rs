//! Отказ движка кодом и значениями: в таком виде он переходит из помощника в окно, а слова к нему подбирает
//! тот, кто показывает.
//!
//! Подробности FFmpeg и драйвера сюда не попадают: они остаются в журнале того, у кого случились.
use media_engine::error::{EngineError, StreamKind};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// `file` — имя файла без пути: полного пути человеку не показывают.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EngineRefusal {
    FileMissing {
        file: String,
    },
    CannotOpen {
        file: String,
    },
    NoPicture {
        file: String,
    },
    NoSound {
        file: String,
    },
    CannotDecode {
        file: String,
    },
    NoSoundOutput,
    NoMicrophone,
    /// Ошибка в коде эффекта. `effect` — эффект и его файл.
    BrokenEffect {
        effect: String,
    },
    GraphicsCard,
    NeuralNetwork,
    Filter,
    NotWritten,
    NotPlayable,
    NothingToTrack,
    SurfaceChanges,
    Cancelled,
}

impl From<&EngineError> for EngineRefusal {
    fn from(error: &EngineError) -> Self {
        let name = |path: &Path| {
            let name = path.file_name().unwrap_or(path.as_os_str());
            name.to_string_lossy().into_owned()
        };
        match error {
            EngineError::SourceMissing(path) => Self::FileMissing { file: name(path) },
            EngineError::Open { path, .. } => Self::CannotOpen { file: name(path) },
            EngineError::NoStream { path, kind } => {
                let file = name(path);
                match kind {
                    StreamKind::Video => Self::NoPicture { file },
                    StreamKind::Audio => Self::NoSound { file },
                }
            }
            EngineError::Decode { path, .. } => Self::CannotDecode { file: name(path) },
            EngineError::AudioDevice(_) => Self::NoSoundOutput,
            EngineError::Microphone(_) => Self::NoMicrophone,
            EngineError::Shader { file, .. } => Self::BrokenEffect {
                effect: file.clone(),
            },
            EngineError::Gpu(_) => Self::GraphicsCard,
            EngineError::Neural(_) => Self::NeuralNetwork,
            EngineError::Filter { .. } => Self::Filter,
            EngineError::Encode(_) | EngineError::Output { .. } => Self::NotWritten,
            EngineError::InvalidRequest(_) => Self::NotPlayable,
            EngineError::NothingToTrack => Self::NothingToTrack,
            EngineError::SurfaceChanges => Self::SurfaceChanges,
            EngineError::Cancelled => Self::Cancelled,
        }
    }
}
