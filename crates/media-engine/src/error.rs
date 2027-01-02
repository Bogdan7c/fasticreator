//! Ошибки движка. Причина от FFmpeg сохраняется словами: её показывает интерфейс.
use gpu::GpuFault;
use std::path::{Path, PathBuf};

/// Вид потока, которого не хватило в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
}

/// Отказ видеокарты: вид — для решений программы, слова — для человека.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardFailure {
    pub fault: GpuFault,
    pub reason: String,
}

impl std::fmt::Display for CardFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.reason)
    }
}

/// Одни слова: вид такого отказа программе ничего не подсказывает.
impl From<String> for CardFailure {
    fn from(reason: String) -> Self {
        Self {
            fault: GpuFault::Other,
            reason,
        }
    }
}

impl From<&str> for CardFailure {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

/// Отказ нейросети. `fault` известен, если виновата видеокарта, а не веса или устройство самой сети.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeuralFailure {
    pub fault: Option<GpuFault>,
    pub reason: String,
}

impl std::fmt::Display for NeuralFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.reason)
    }
}

impl From<String> for NeuralFailure {
    fn from(reason: String) -> Self {
        Self {
            fault: None,
            reason,
        }
    }
}

impl From<&str> for NeuralFailure {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    #[error("файл не найден: {0}")]
    SourceMissing(PathBuf),
    #[error("не удалось открыть {path}: {reason}")]
    Open { path: PathBuf, reason: String },
    /// Файл заменили, пока из него читали: посчитанное — уже не о нём.
    #[error("файл изменился, пока его читали: {0}")]
    SourceChanged(PathBuf),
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
    /// Файл с этим именем уже есть, а заменять его не разрешали.
    #[error("место занято: {0}")]
    PlaceTaken(PathBuf),
    /// На месте папки, в которую разрешили писать, теперь другая или ссылка.
    #[error("папка подменена: {0}")]
    FolderChanged(PathBuf),
    #[error("видеокарта: {0}")]
    Gpu(CardFailure),
    /// Виноват код эффекта, а не видеокарта. `file` — эффект и его файл.
    #[error("ошибка шейдера {file}: {fault}")]
    Shader {
        file: String,
        fault: gpu::ShaderFault,
    },
    #[error("нейросеть: {0}")]
    Neural(NeuralFailure),
    #[error("звуковое устройство: {0}")]
    AudioDevice(String),
    #[error("микрофон: {0}")]
    Microphone(String),
    /// Включить его разрешали до срока, а диск или само устройство заняли больше. Он так и не включался.
    #[error("микрофон не включали: пока до него дошло, разрешение устарело")]
    MicrophoneLate,
    /// Система так и не открыла его за отведённый срок.
    #[error("микрофон не отвечает")]
    MicrophoneSilent,
    #[error("недопустимые параметры: {0}")]
    InvalidRequest(String),
    /// Расчёт сорвался, и предмет этого кадра стоит там, где его застал отказ. Показу довольно и этого, а готовый файл вышел бы неверным.
    #[error("физика не посчиталась, и предметы стоят не на своих местах")]
    PhysicsBroke,
    /// В рамке нет узора, который можно узнать в другом кадре.
    #[error("на предмете не за что зацепиться")]
    NothingToTrack,
    /// Экран, который сам показывает картинку, неотличим от закрытого рукой.
    #[error("поверхность меняется сама, и закрытое на ней не узнать")]
    SurfaceChanges,
    /// Кадр плёнки с маской не прочесть: он записан не до конца или испортился на диске. Остальные кадры целы.
    #[error("в плёнке {0} испорчен кадр")]
    FilmDamaged(PathBuf),
    /// Предмет к этому кадру не вырезан. Показ в таком случае показывает клип целиком, а в готовом файле это вернуло бы фон, который человек убрал. `clip` — номер
    /// клипа монтажа.
    #[error("предмет на клипе {clip} не вырезан")]
    NotCutOut { clip: u64 },
    /// Что проходит перед клипом `clip`, к этому кадру не посчитано, и в готовом файле он лёг бы поверх. Показ пока показывает его открытым.
    #[error("накидка перед клипом {clip} не готова")]
    NotCovered { clip: u64 },
    /// Путь камеры у клипа `clip` не посчитан, и в готовом файле вернулась бы тряска. Показ пока показывает его снятым.
    #[error("тряска на клипе {clip} не убрана")]
    NotSteadied { clip: u64 },
    /// Маску прямо сейчас вырезает кто-то другой: писать в плёнку может кто-то один. Дождаться его не вышло.
    #[error("плёнку {0} пишет кто-то другой")]
    FilmBusy(PathBuf),
    /// В этом процессе уже закрывали декодер видеоблока: открытый теперь кодер подвесил бы видеокарту. Дело пишущего — открывать его раньше, а работу повторит свежий процесс.
    #[error("кодер просят открыть после закрытого декодера: в этом процессе нельзя")]
    VideoBlockSpent,
    /// Работу остановил пользователь: это не сбой.
    #[error("работа отменена")]
    Cancelled,
}

impl EngineError {
    /// Отказ видеокарты известного вида.
    pub(crate) fn gpu(fault: GpuFault, reason: impl Into<String>) -> Self {
        Self::Gpu(CardFailure {
            fault,
            reason: reason.into(),
        })
    }

    /// Вид отказа видеокарты, чьей бы работой она ни была занята. `None`: виновата не она.
    pub fn gpu_fault(&self) -> Option<GpuFault> {
        match self {
            Self::Gpu(failure) => Some(failure.fault),
            Self::Neural(failure) => failure.fault,
            Self::Shader { .. } => Some(GpuFault::Shader),
            _ => None,
        }
    }

    /// Файл, с которым беда. `None` — она не в файле или файл не исходный.
    pub fn source_file(&self) -> Option<&Path> {
        match self {
            Self::SourceMissing(path)
            | Self::Open { path, .. }
            | Self::NoStream { path, .. }
            | Self::Decode { path, .. } => Some(path),
            _ => None,
        }
    }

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
            other => Self::gpu(other.fault(), other.to_string()),
        }
    }
}

impl From<neural::NeuralError> for EngineError {
    fn from(error: neural::NeuralError) -> Self {
        let fault = match &error {
            neural::NeuralError::Gpu(failure) => Some(failure.fault()),
            _ => None,
        };
        Self::Neural(NeuralFailure {
            fault,
            reason: error.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpu::GpuError;

    /// Вид отказа доходит до приложения, а слова для человека остаются прежними.
    #[test]
    fn a_card_failure_keeps_its_kind_and_its_words() {
        let failures = [
            (
                GpuError::Lost("отправка работы".into()),
                GpuFault::Lost,
                "видеокарта: видеокарта потеряна: отправка работы",
            ),
            (
                GpuError::OutOfMemory("Canvases: занято".into()),
                GpuFault::OutOfMemory,
                "видеокарта: не хватило видеопамяти: Canvases: занято",
            ),
            (
                GpuError::Timeout {
                    stage: "ожидание видеокарты",
                },
                GpuFault::Timeout,
                "видеокарта: ожидание видеокарты: ожидание видеокарты дольше срока",
            ),
        ];
        for (failure, fault, words) in failures {
            let error = EngineError::from(failure);
            assert_eq!(error.gpu_fault(), Some(fault));
            assert_eq!(error.to_string(), words);
        }
        // Нейросети занимают больше всех видеопамяти: их отказ говорит о виде то же, а словами — о нейросети.
        let hungry = neural::NeuralError::Gpu(GpuError::OutOfMemory("Tensors: занято".into()));
        let hungry = EngineError::from(hungry);
        assert_eq!(hungry.gpu_fault(), Some(GpuFault::OutOfMemory));
        assert_eq!(
            hungry.to_string(),
            "нейросеть: не хватило видеопамяти: Tensors: занято"
        );
        let spoiled = neural::NeuralError::Weights("файл короче".into());
        assert_eq!(EngineError::from(spoiled).gpu_fault(), None);
        let plain = EngineError::Gpu("расчёт физики прервался".into());
        assert_eq!(plain.gpu_fault(), Some(GpuFault::Other));
        assert_eq!(plain.to_string(), "видеокарта: расчёт физики прервался");
        assert_eq!(EngineError::Cancelled.gpu_fault(), None);
    }
}
