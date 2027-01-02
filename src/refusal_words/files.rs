//! Слова о том, почему файл проекта не прочитан или не записан.
use super::montage::{clip_error_text, marker_error_text, model_value_text};
use crate::{
    model::project::restore::RestoreError,
    project_file::{LoadError, WriteError},
    session::project::NotKept,
};
use std::io::ErrorKind;

// Переводим причину отказа чтения файла в короткий текст.
pub(crate) fn load_error_text(
    // Причина отказа чтения.
    error: &LoadError,
) -> String {
    // Не сливаем разные причины в одно общее «не получилось».
    match error {
        // Файл прочитать не удалось: называем вид отказа ввода-вывода.
        LoadError::Read { kind, .. } => read_error_text(*kind).to_string(),
        // Текст файла повреждён: называем место.
        LoadError::Malformed { line, column, .. } => {
            format!("the file is damaged at line {line}, column {column}")
        }
        LoadError::NotTheChosen { .. } => "another project lies there now".to_string(),
        LoadError::ChosenIsGone { .. } => {
            "this copy was removed while you were being asked".to_string()
        }
        // Файл принадлежит другому приложению.
        LoadError::NotAProjectFile { .. } => "the file is not an Fasticreator project".to_string(),
        // Версия формата новее: подсказываем, что делать.
        LoadError::UnsupportedVersion { found, supported } => {
            format!("the file uses format version {found}, this build reads version {supported}")
        }
        // Значение из файла недопустимо: называем причину модели.
        LoadError::Value(error) => model_value_text(*error).to_string(),
        LoadError::BrokenMusic => "the file contains broken notes or tempo".to_string(),
        LoadError::BrokenVariant { name } => format!("the file contains a broken variant “{name}”"),
        LoadError::TooManyVariants { found, most } => {
            format!("the file has {found} variants, and this version reads up to {most}")
        }
        LoadError::VariantNumbersEnded { .. } => {
            "the count of variants in the file is broken".to_string()
        }
        LoadError::BrokenTable => "the file contains a broken table".to_string(),
        LoadError::BrokenSpeechFix => "the file contains a broken speech correction".to_string(),
        LoadError::UnknownColorProfile { key } => {
            format!("the file uses an unknown color profile “{key}”")
        }
        LoadError::BrokenLut { name } => {
            format!("the color lookup table “{name}” in the file is broken")
        }
        LoadError::BrokenKnob { name } => {
            format!("the file contains a broken effect setting “{name}”")
        }
        LoadError::UnknownShape(name) => {
            format!("the file uses the shape \"{name}\", which this version does not know")
        }
        LoadError::BrokenPath => "the file contains a broken pen path".to_string(),
        LoadError::BrokenTextPart => "the file contains a broken title".to_string(),
        LoadError::BrokenEffectFolder => "the file contains a broken effect folder".to_string(),
        LoadError::BrokenTrackedObject { name } => {
            format!("the file contains a broken track of \"{name}\"")
        }
        LoadError::BrokenFollow { .. } => {
            "the file contains a broken link to a tracked object".to_string()
        }
        LoadError::BrokenMask { .. } => "the file contains an invalid mask".to_string(),
        LoadError::Keyframe(_) => "the file contains an invalid keyframe track".to_string(),
        // Документ не собирается: называем причину сборки.
        LoadError::Restore(error) => restore_error_text(error),
    }
}

// Переводим причину отказа сборки документа в короткий текст.
fn restore_error_text(
    // Причина отказа сборки.
    error: &RestoreError,
) -> String {
    // Разбираем причину по видам.
    match error {
        // Повторяющийся номер объекта.
        RestoreError::DuplicateId { value, .. } => {
            format!("two objects share identifier {value}")
        }
        // Нулевой номер не выдаётся документом.
        RestoreError::ZeroId { .. } => "the file uses a zero identifier".to_string(),
        // Источник не прошёл проверки модели.
        RestoreError::EmptyCompound => "a compound clip has no length".to_string(),
        RestoreError::SourceRejected(error) => model_value_text(*error).to_string(),
        // Клип ссылается на отсутствующий источник или нарушает диапазон.
        RestoreError::ClipRejected(error) => clip_error_text(*error).to_string(),
        // Маркер нарушает правила линейки.
        RestoreError::MarkerRejected(error) => marker_error_text(*error).to_string(),
        // Свободных номеров больше нет.
        RestoreError::IdSpaceExhausted => "the document has no free identifiers".to_string(),
    }
}

// Переводим вид отказа ввода-вывода в короткий текст.
fn read_error_text(
    // Вид отказа ввода-вывода.
    kind: std::io::ErrorKind,
) -> &'static str {
    // Разбираем виды отказа, которые различимы для пользователя.
    match kind {
        // Файла нет по указанному пути.
        std::io::ErrorKind::NotFound => "the file does not exist",
        // Доступа к файлу или каталогу нет.
        std::io::ErrorKind::PermissionDenied => "access is denied",
        // Путь оказался каталогом.
        std::io::ErrorKind::IsADirectory => "the path is a folder",
        // Остальные отказы описываем общим текстом без выдумывания причины.
        _ => "the file could not be read",
    }
}

// Переводим причину отказа записи файла в короткий текст.
pub(crate) fn write_error_text(
    // Причина отказа записи.
    error: &WriteError,
) -> String {
    // Разбираем причину по видам.
    match error {
        // Документ не удалось превратить в текст файла.
        WriteError::NotSerializable { .. } => "the document cannot be written".to_string(),
        WriteError::TooManyVariants { found, most } => {
            format!("the project has {found} variants, and a file holds up to {most}")
        }
        // Запись не удалась: называем вид отказа ввода-вывода.
        WriteError::Write { kind, .. } => disk_error_text(*kind).to_string(),
        WriteError::Changed { .. } => "it was changed by another program".to_string(),
        WriteError::PlaceTaken { .. } => "a file with this name already exists".to_string(),
        WriteError::NotConfirmed { .. } => {
            "the file is written, but the disk reported an error and may lose it".to_string()
        }
        WriteError::NoLongerWanted { .. } => "the disk answered too late".to_string(),
        WriteError::PlaceIsGone { .. } => "the disk it was on is not connected".to_string(),
    }
}

/// Почему диск не принял файл.
fn disk_error_text(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "the disk is full",
        ErrorKind::ReadOnlyFilesystem => "the disk is read-only",
        // Так говорим мы сами, когда споткнулись посреди дела: у диска для его бед есть свои имена.
        ErrorKind::Other => "the editor itself failed on it",
        ErrorKind::ResourceBusy => "another program is changing the file",
        ErrorKind::NotFound => "the folder does not exist",
        ErrorKind::PermissionDenied => "access is denied",
        ErrorKind::IsADirectory => "the path is a folder",
        _ => "the file could not be written",
    }
}

/// Почему работу не положить и в сторону.
pub(crate) fn not_kept_text(why: &NotKept) -> String {
    match why {
        NotKept::Disk(kind) => disk_error_text(*kind).to_owned(),
        NotKept::File(error) => write_error_text(error),
        NotKept::TooSlow => "the disk does not answer".to_owned(),
        NotKept::NoPlace => "there is no folder to keep it in".to_owned(),
        NotKept::Outdated => "newer work is already kept".to_owned(),
    }
}
