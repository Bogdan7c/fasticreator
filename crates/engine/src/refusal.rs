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
pub enum EngineRefusal {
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
    /// Файл заменили, пока по нему считали.
    FileChanged {
        file: String,
    },
    NoSoundOutput,
    NoMicrophone,
    /// Разрешение включить микрофон устарело, пока ждали диска или устройства.
    MicrophoneLate,
    /// Микрофон не открылся за отведённый срок.
    MicrophoneSilent,
    /// Ошибка в коде эффекта. `effect` — эффект и его файл.
    BrokenEffect {
        effect: String,
    },
    GraphicsCard,
    /// Физика не посчиталась: предметы, которые падают, остались бы стоять.
    Physics,
    /// Файл с готовой физикой пропал или испортился, пока по нему писали видео.
    PhysicsLost,
    NeuralNetwork,
    Filter,
    NotWritten,
    /// Файл с этим именем уже есть, а заменять его не разрешали.
    PlaceTaken {
        file: String,
    },
    /// На месте разрешённой папки теперь другая.
    FolderChanged,
    /// Пока видео ждало или писалось, файл на его месте стал исходником открытого проекта.
    OverSource,
    /// Сверить место видео с исходниками не вышло: этот файл не отвечает или не читается.
    FileSilent {
        file: String,
    },
    NotPlayable,
    NothingToTrack,
    SurfaceChanges,
    /// Помощник так долго молчал, что ждать его перестали.
    HelperSilent,
    /// Помощник дописал файл, а редактор так и не сказал, ставить ли его на место.
    EditorSilent,
    /// То, что в редакторе ведёт экспорт, упало посреди этого видео.
    ExportCrashed,
    /// Маску вырезает кто-то другой, и дождаться его не вышло.
    FilmBusy,
    /// Готовую маску не прочесть с диска.
    FilmDamaged,
    /// Предмет вырезан не на всех кадрах, и готовый файл показал бы убранный фон. `clip` — имя клипа, `number` — его номер: имён чужим программам не называют.
    NotCutOut {
        clip: String,
        number: Option<u64>,
    },
    /// Клип в готовом файле лёг бы поверх того, что проходит перед ним. `clip` и `number` — те же.
    NotCovered {
        clip: String,
        number: Option<u64>,
    },
    /// Тряску у клипа просили убрать, а путь камеры не посчитан: в готовый файл она бы вернулась. `clip` и `number` — те же.
    NotSteadied {
        clip: String,
        number: Option<u64>,
    },
    /// Помощник просил кодер уже после закрытого декодера: открой он его, зависла бы видеокарта.
    VideoBlockSpent,
    Cancelled,
}

/// Исходника нет на месте. Так эту беду зовут, кто бы её ни заметил: движок посреди работы или помощник до неё.
pub(crate) const FILE_MISSING: &str = "file_missing";

impl EngineRefusal {
    /// Постоянное имя отказа без имён файлов: то же, под которым он идёт в сообщении помощника.
    pub const fn name(&self) -> &'static str {
        match self {
            Self::FileMissing { .. } => FILE_MISSING,
            Self::CannotOpen { .. } => "cannot_open",
            Self::NoPicture { .. } => "no_picture",
            Self::NoSound { .. } => "no_sound",
            Self::CannotDecode { .. } => "cannot_decode",
            Self::FileChanged { .. } => "file_changed",
            Self::NoSoundOutput => "no_sound_output",
            Self::NoMicrophone => "no_microphone",
            Self::MicrophoneLate => "microphone_late",
            Self::MicrophoneSilent => "microphone_silent",
            Self::BrokenEffect { .. } => "broken_effect",
            Self::GraphicsCard => "graphics_card",
            Self::Physics => "physics",
            Self::PhysicsLost => "physics_lost",
            Self::NeuralNetwork => "neural_network",
            Self::Filter => "filter",
            Self::NotWritten => "not_written",
            Self::PlaceTaken { .. } => "place_taken",
            Self::FolderChanged => "folder_changed",
            Self::OverSource => "over_source",
            Self::FileSilent { .. } => "file_silent",
            Self::NotPlayable => "not_playable",
            Self::NothingToTrack => "nothing_to_track",
            Self::SurfaceChanges => "surface_changes",
            Self::HelperSilent => "helper_silent",
            Self::EditorSilent => "editor_silent",
            Self::ExportCrashed => "export_crashed",
            Self::FilmBusy => "film_busy",
            Self::FilmDamaged => "film_damaged",
            Self::NotCutOut { .. } => "not_cut_out",
            Self::NotCovered { .. } => "not_covered",
            Self::NotSteadied { .. } => "not_steadied",
            Self::VideoBlockSpent => "video_block_spent",
            Self::Cancelled => "cancelled",
        }
    }
}

impl EngineRefusal {
    /// Отказ по его постоянному имени. `file` — о каком файле или клипе речь: заказчику имени не называют, а окно узнаёт его само. `None` — имени
    /// такого нет или оно о файле, а о каком, неизвестно.
    pub fn named(name: &str, file: Option<&str>) -> Option<Self> {
        let about_file = |own: fn(String) -> Self| file.map(|file| own(file.to_owned()));
        Some(match name {
            FILE_MISSING => about_file(|file| Self::FileMissing { file })?,
            "cannot_open" => about_file(|file| Self::CannotOpen { file })?,
            "no_picture" => about_file(|file| Self::NoPicture { file })?,
            "no_sound" => about_file(|file| Self::NoSound { file })?,
            "cannot_decode" => about_file(|file| Self::CannotDecode { file })?,
            "file_changed" => about_file(|file| Self::FileChanged { file })?,
            "place_taken" => about_file(|file| Self::PlaceTaken { file })?,
            "broken_effect" => about_file(|effect| Self::BrokenEffect { effect })?,
            "no_sound_output" => Self::NoSoundOutput,
            "no_microphone" => Self::NoMicrophone,
            "microphone_late" => Self::MicrophoneLate,
            "microphone_silent" => Self::MicrophoneSilent,
            "graphics_card" => Self::GraphicsCard,
            "physics" => Self::Physics,
            "physics_lost" => Self::PhysicsLost,
            "neural_network" => Self::NeuralNetwork,
            "filter" => Self::Filter,
            "not_written" => Self::NotWritten,
            "folder_changed" => Self::FolderChanged,
            "over_source" => Self::OverSource,
            "file_silent" => about_file(|file| Self::FileSilent { file })?,
            "not_playable" => Self::NotPlayable,
            "nothing_to_track" => Self::NothingToTrack,
            "surface_changes" => Self::SurfaceChanges,
            "helper_silent" => Self::HelperSilent,
            "editor_silent" => Self::EditorSilent,
            "export_crashed" => Self::ExportCrashed,
            "film_busy" => Self::FilmBusy,
            "film_damaged" => Self::FilmDamaged,
            "not_cut_out" => about_file(|clip| Self::NotCutOut { clip, number: None })?,
            "not_covered" => about_file(|clip| Self::NotCovered { clip, number: None })?,
            "not_steadied" => about_file(|clip| Self::NotSteadied { clip, number: None })?,
            "video_block_spent" => Self::VideoBlockSpent,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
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
            EngineError::SourceChanged(path) => Self::FileChanged { file: name(path) },
            EngineError::AudioDevice(_) => Self::NoSoundOutput,
            EngineError::Microphone(_) => Self::NoMicrophone,
            EngineError::MicrophoneLate => Self::MicrophoneLate,
            EngineError::MicrophoneSilent => Self::MicrophoneSilent,
            EngineError::Shader { file, .. } => Self::BrokenEffect {
                effect: file.clone(),
            },
            EngineError::Gpu(_) => Self::GraphicsCard,
            EngineError::Neural(_) => Self::NeuralNetwork,
            EngineError::Filter { .. } => Self::Filter,
            EngineError::Encode(_) | EngineError::Output { .. } => Self::NotWritten,
            EngineError::PlaceTaken(path) => Self::PlaceTaken { file: name(path) },
            EngineError::FolderChanged(_) => Self::FolderChanged,
            EngineError::InvalidRequest(_) => Self::NotPlayable,
            EngineError::PhysicsBroke => Self::Physics,
            EngineError::NothingToTrack => Self::NothingToTrack,
            EngineError::SurfaceChanges => Self::SurfaceChanges,
            EngineError::FilmBusy(_) => Self::FilmBusy,
            EngineError::FilmDamaged(_) => Self::FilmDamaged,
            EngineError::NotCutOut { clip } => Self::NotCutOut {
                clip: format!("clip {clip}"),
                number: Some(*clip),
            },
            EngineError::NotCovered { clip } => Self::NotCovered {
                clip: format!("clip {clip}"),
                number: Some(*clip),
            },
            EngineError::NotSteadied { clip } => Self::NotSteadied {
                clip: format!("clip {clip}"),
                number: Some(*clip),
            },
            EngineError::VideoBlockSpent => Self::VideoBlockSpent,
            EngineError::Cancelled => Self::Cancelled,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имя, которое слышит клиент, и имя в сообщении помощника — одно, а имени файла в нём нет.
    #[test]
    fn a_refusal_is_named_the_same_everywhere() {
        let file = || "secret.mov".to_owned();
        let all = [
            EngineRefusal::FileMissing { file: file() },
            EngineRefusal::CannotOpen { file: file() },
            EngineRefusal::NoPicture { file: file() },
            EngineRefusal::NoSound { file: file() },
            EngineRefusal::CannotDecode { file: file() },
            EngineRefusal::FileChanged { file: file() },
            EngineRefusal::NoSoundOutput,
            EngineRefusal::NoMicrophone,
            EngineRefusal::MicrophoneLate,
            EngineRefusal::MicrophoneSilent,
            EngineRefusal::BrokenEffect { effect: file() },
            EngineRefusal::GraphicsCard,
            EngineRefusal::Physics,
            EngineRefusal::PhysicsLost,
            EngineRefusal::NeuralNetwork,
            EngineRefusal::Filter,
            EngineRefusal::NotWritten,
            EngineRefusal::PlaceTaken { file: file() },
            EngineRefusal::FolderChanged,
            EngineRefusal::OverSource,
            EngineRefusal::FileSilent { file: file() },
            EngineRefusal::NotPlayable,
            EngineRefusal::NothingToTrack,
            EngineRefusal::SurfaceChanges,
            EngineRefusal::FilmBusy,
            EngineRefusal::FilmDamaged,
            EngineRefusal::NotCutOut {
                clip: file(),
                number: None,
            },
            EngineRefusal::NotCovered {
                clip: file(),
                number: None,
            },
            EngineRefusal::NotSteadied {
                clip: file(),
                number: None,
            },
            EngineRefusal::VideoBlockSpent,
            EngineRefusal::Cancelled,
        ];
        for refusal in all {
            let written = serde_json::to_string(&refusal).unwrap();
            assert!(
                written.contains(&format!("\"{}\"", refusal.name())),
                "{written}"
            );
            assert!(!refusal.name().contains("secret"));
            let read = EngineRefusal::named(refusal.name(), Some("secret.mov"));
            assert_eq!(read, Some(refusal), "по имени отказ узнают обратно");
        }
        assert_eq!(EngineRefusal::named("cannot_open", None), None);
        assert_eq!(EngineRefusal::named("no such refusal", Some("a")), None);
    }
}
