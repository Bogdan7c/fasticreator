//! Отказы экспорта постоянными именами. Слова помощника наружу не идут: в них пути, имена исходников и подробности системы.
use crate::{
    export::ExportValidationError, helper_channel::HelperFailure, model::ids::ClipId,
    refusal::EngineRefusal,
};
use kernel::reasons;
use operations::wire::ids::Numbered as _;
use protocol::{Refusal, RefusalCode};
use std::path::Path;

/// Каким отказом кончается каждая из бед, которые видно до начала. Окно по нему находит прежние слова своей формы, поэтому таблица одна на обе
/// стороны.
const BEFORE_IT_STARTS: [(ExportValidationError, &str, &str); 8] = [
    (
        ExportValidationError::MissingFileName,
        reasons::EXPORT_WRONG_EXTENSION,
        "path",
    ),
    (
        ExportValidationError::RangeOutsideDocument,
        reasons::EXPORT_OUTSIDE,
        "range",
    ),
    (
        ExportValidationError::OddFrameSize,
        reasons::EXPORT_ODD_SIZE,
        "size",
    ),
    (
        ExportValidationError::MissingFolder,
        reasons::EXPORT_NO_FOLDER,
        "path",
    ),
    (
        ExportValidationError::WouldReplaceSource,
        reasons::EXPORT_OVER_SOURCE,
        "path",
    ),
    (
        ExportValidationError::AlreadyExporting,
        reasons::EXPORT_SAME_FILE,
        "path",
    ),
    (
        ExportValidationError::PlaceTaken,
        reasons::FILE_EXISTS,
        "path",
    ),
    (
        ExportValidationError::FolderChanged,
        reasons::EXPORT_FOLDER_CHANGED,
        "path",
    ),
];

pub(super) fn not_here(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

pub(super) fn not_startable(error: ExportValidationError) -> Refusal {
    let known = BEFORE_IT_STARTS.iter().find(|(own, ..)| *own == error);
    known.map_or_else(failed, |(_, reason, field)| {
        not_here(reason).in_field(*field)
    })
}

/// Та же беда по отказу действия. `None` — отказали не из-за самого файла: права, проект, очередь.
pub fn why_not_started(refusal: &Refusal) -> Option<ExportValidationError> {
    let reason = refusal.reason.as_deref()?;
    // Путь без начала до диска не доводят, а человек просто не назвал папку.
    if reason == reasons::PATH_NOT_ABSOLUTE {
        return Some(ExportValidationError::MissingFolder);
    }
    let known = BEFORE_IT_STARTS.iter().find(|(_, own, _)| *own == reason);
    known.map(|(error, ..)| *error)
}

/// Место пропало, пока видео ждало своей очереди: строка списка кончается той же бедой, о которой сказал бы и помощник.
pub(super) fn as_failure(error: ExportValidationError, output: &Path) -> HelperFailure {
    let file = output.file_name().unwrap_or_default().to_string_lossy();
    HelperFailure::Engine(match error {
        ExportValidationError::PlaceTaken => EngineRefusal::PlaceTaken {
            file: file.into_owned(),
        },
        ExportValidationError::MissingFolder | ExportValidationError::FolderChanged => {
            EngineRefusal::FolderChanged
        }
        ExportValidationError::WouldReplaceSource => EngineRefusal::OverSource,
        _ => EngineRefusal::NotWritten,
    })
}

/// Путь на диске так и не прочитался: видео не ставят на место, а человеку называют, что именно не отвечает.
pub(super) fn silent(path: &Path) -> HelperFailure {
    let file = path.file_name().unwrap_or(path.as_os_str());
    HelperFailure::Engine(EngineRefusal::FileSilent {
        file: file.to_string_lossy().into_owned(),
    })
}

/// Чем ответить заказчику, когда видео не записалось.
pub(super) fn not_written(reason: &HelperFailure) -> Refusal {
    match reason {
        HelperFailure::Engine(EngineRefusal::PlaceTaken { .. }) => {
            not_startable(ExportValidationError::PlaceTaken)
        }
        HelperFailure::Engine(EngineRefusal::FolderChanged) => {
            not_startable(ExportValidationError::FolderChanged)
        }
        HelperFailure::Engine(EngineRefusal::OverSource) => {
            not_startable(ExportValidationError::WouldReplaceSource)
        }
        other => {
            let failed = match other.name() {
                Some(why) => failed().with("why", why),
                None => failed(),
            };
            match other {
                // Имени клипа чужой программе не называют, а по номеру она его найдёт.
                HelperFailure::Engine(
                    EngineRefusal::NotCutOut {
                        number: Some(number),
                        ..
                    }
                    | EngineRefusal::NotCovered {
                        number: Some(number),
                        ..
                    }
                    | EngineRefusal::NotSteadied {
                        number: Some(number),
                        ..
                    },
                ) => failed.with("clip", ClipId::from_value(*number).name()),
                _ => failed,
            }
        }
    }
}

pub(super) fn failed() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::EXPORT_FAILED)
}
