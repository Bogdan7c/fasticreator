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
    #[error("ошибка шейдера {label}: {fault}")]
    Shader { label: String, fault: ShaderFault },
    #[error("{stage}: ожидание видеокарты дольше срока")]
    Timeout { stage: &'static str },
    #[error("{stage}: {reason}")]
    Failed { stage: &'static str, reason: String },
}

/// Вид отказа: по нему программа решает, что делать дальше. Слова для человека остаются в [`GpuError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuFault {
    /// Подходящей видеокарты нет.
    Unavailable,
    /// Устройство потеряно: спасают документ, а рисовать дальше нечем.
    Lost,
    /// Памяти не хватило: помогает освободить её или взять меньше.
    OutOfMemory,
    /// Срок вышел, а работа ещё идёт.
    Timeout,
    /// Виноват текст шейдера, а не видеокарта.
    Shader,
    /// Остальное: вид отказа программе ничего не подсказывает.
    Other,
}

/// Что не так в тексте шейдера.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderFault {
    /// Суть одной строкой.
    pub summary: String,
    /// Строка проверенного текста, считая с единицы. `None` — место неизвестно.
    pub line: Option<u32>,
    /// Всё, что сказал сборщик: с выдержкой из текста.
    pub report: String,
}

impl From<String> for ShaderFault {
    fn from(reason: String) -> Self {
        Self {
            summary: reason.clone(),
            line: None,
            report: reason,
        }
    }
}

impl std::fmt::Display for ShaderFault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.report)
    }
}

impl GpuError {
    /// Вид отказа без слов.
    pub const fn fault(&self) -> GpuFault {
        match self {
            Self::Unavailable(_) => GpuFault::Unavailable,
            Self::Lost(_) => GpuFault::Lost,
            Self::OutOfMemory(_) => GpuFault::OutOfMemory,
            Self::Timeout { .. } => GpuFault::Timeout,
            Self::Shader { .. } => GpuFault::Shader,
            Self::Failed { .. } => GpuFault::Other,
        }
    }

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
