//! Ошибки видеокарты словами, а не кодами.
use ash::vk;

pub type Result<T, E = GpuError> = std::result::Result<T, E>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GpuError {
    /// Подходящей видеокарты или драйвера нет.
    #[error("нет подходящей видеокарты: {0}")]
    Unavailable(String),
    /// Драйвер сбросил видеокарту: продолжать работу с этим устройством нельзя.
    #[error("видеокарта потеряна: {0}")]
    Lost(String),
    #[error("не хватило видеопамяти: {0}")]
    OutOfMemory(String),
    #[error("ошибка шейдера {label}: {reason}")]
    Shader { label: String, reason: String },
    #[error("{stage}: ожидание видеокарты дольше срока")]
    Timeout { stage: &'static str },
    #[error("{stage}: {reason}")]
    Failed { stage: &'static str, reason: String },
}

impl GpuError {
    pub(crate) fn failed(stage: &'static str, reason: impl std::fmt::Display) -> Self {
        Self::Failed {
            stage,
            reason: reason.to_string(),
        }
    }

    /// Переводит код Vulkan; `stage` говорит, что в этот момент делали.
    pub(crate) fn vulkan(stage: &'static str, code: vk::Result) -> Self {
        match code {
            vk::Result::ERROR_DEVICE_LOST => Self::Lost(stage.into()),
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY | vk::Result::ERROR_OUT_OF_HOST_MEMORY => {
                Self::OutOfMemory(stage.into())
            }
            vk::Result::TIMEOUT => Self::Timeout { stage },
            other => Self::failed(stage, other),
        }
    }
}

/// Подпись этапа к коду Vulkan.
pub(crate) trait Stage<T> {
    fn stage(self, stage: &'static str) -> Result<T>;
}

impl<T> Stage<T> for std::result::Result<T, vk::Result> {
    fn stage(self, stage: &'static str) -> Result<T> {
        self.map_err(|code| GpuError::vulkan(stage, code))
    }
}
