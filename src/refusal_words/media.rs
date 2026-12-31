//! Отказы служб о файлах, звуке и речи словами.
use super::works::work_refusal_text;
use crate::engine::cache_care::CacheKind;
use kernel::reasons;
use protocol::{Refusal, Value};
use std::{io::ErrorKind, path::Path};

/// Слова к причине, если она отсюда.
pub(super) fn words_for(reason: &str) -> Option<&'static str> {
    Some(match reason {
        reasons::CAPTIONS_NONE => "There are no visible subtitles here.",
        reasons::CACHE_NOT_CLEARED => "Some of the cache could not be removed from the disk.",
        reasons::MEDIA_NO_FILE => "This was made in the editor and has no file to read again.",
        reasons::MEDIA_IS_TEMPLATE => "This is a graphic template. Import it into Templates.",
        reasons::MEDIA_ONE_PICTURE => "Particles take one picture.",
        reasons::MEDIA_NOT_A_PICTURE => "Particles take an image or a video.",
        reasons::SPEECH_MODEL_MISSING => {
            "The speech model is not on this computer. Download it first."
        }
        reasons::SPEECH_NOT_RUN => {
            "The speech model could not run on the graphics card. \
             Close other programs that use it, or choose a smaller model."
        }
        reasons::SPEECH_STOPPED => "Transcribing was stopped.",
        reasons::VOICE_NOT_CLEANED => "Turn on Clean voice for this clip first.",
        reasons::TABLE_IS_WORKBOOK => {
            "Workbooks cannot be read. Save it as CSV and import that file."
        }
        _ => return None,
    })
}

/// Отказ, в котором важны подробности. `None` — причина не отсюда.
pub(super) fn told_in_full(refusal: &Refusal) -> Option<String> {
    let shelves = |name: &str| {
        let kinds = refusal.details.get(name).cloned().unwrap_or_default();
        let kinds: Vec<CacheKind> = serde_json::from_value(kinds).unwrap_or_default();
        kinds.into_iter().map(CacheKind::label).collect::<Vec<_>>()
    };
    match refusal.reason.as_deref()? {
        reasons::CACHE_IN_EXPORT => Some(format!(
            "The export that is running needs this: {}. Clear it when the export ends. You can clear these now: {}.",
            shelves("after_export").join(", "),
            shelves("now").join(", "),
        )),
        reasons::CACHE_HELD => Some(format!(
            "Still being written to the disk: {}. Try again in a moment.",
            shelves("held").join(", ")
        )),
        _ => None,
    }
}

/// Что с файлом не так: продолжение фразы «файл не читается: …». `None` — беда не с ним.
fn file_trouble(refusal: &Refusal) -> Option<String> {
    let number = |name: &str| refusal.details.get(name).and_then(Value::as_u64);
    let why = refusal.details.get("why").and_then(Value::as_str);
    let words = match refusal.reason.as_deref()? {
        reasons::MEDIA_FILE_MISSING => "it was moved, renamed or deleted",
        reasons::MEDIA_FILE_CLOSED => "there is no permission to open it",
        reasons::MEDIA_NOT_A_FILE => "it is not a file",
        reasons::MEDIA_FILE_TOO_LARGE => {
            let most = number("most").unwrap_or_default() / (1024 * 1024);
            return Some(format!("it is larger than {most} MB"));
        }
        reasons::MEDIA_FILE_CHANGED => "it changed while it was being read. Try again",
        reasons::MEDIA_FILE_RESTLESS => "it keeps changing",
        reasons::MEDIA_DISK_SILENT => "its disk does not answer",
        reasons::MEDIA_NOT_WANTED => "what it was meant for is gone",
        reasons::DRAWING_UNREADABLE
        | reasons::TABLE_UNREADABLE
        | reasons::MEDIA_FILE_UNREADABLE => why.unwrap_or("the disk could not read it"),
        _ => return None,
    };
    Some(words.to_owned())
}

/// Почему не читается файл, за которым идёт вещь проекта.
pub(crate) fn file_trouble_text(refusal: &Refusal) -> String {
    file_trouble(refusal).unwrap_or_else(|| work_refusal_text(refusal, None))
}

/// Почему файл не лёг в проект.
pub(crate) fn not_imported_text(file: &Path, refusal: &Refusal) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    let name = name.to_string_lossy();
    match file_trouble(refusal) {
        Some(trouble) => format!("{name} was not imported: {trouble}."),
        None => format!(
            "{name} was not imported. {}",
            work_refusal_text(refusal, None)
        ),
    }
}

/// Почему субтитры не легли в файл.
pub(crate) fn subtitles_not_saved_text(refusal: &Refusal) -> String {
    let why = refusal.details.get("why").and_then(Value::as_str);
    let why = why.filter(|_| refusal.reason.as_deref() == Some(reasons::RESULT_NOT_STORED));
    let is = |kind: ErrorKind| why == Some(kind.to_string().as_str());
    if is(ErrorKind::PermissionDenied) || is(ErrorKind::ReadOnlyFilesystem) {
        "The subtitles were not saved: this folder is read-only.".to_owned()
    } else if is(ErrorKind::StorageFull) {
        "The subtitles were not saved: the disk is full.".to_owned()
    } else if refusal.reason.as_deref() == Some(reasons::EXPORT_NO_FOLDER) {
        "The subtitles were not saved: this folder is not there.".to_owned()
    } else if let Some(why) = why {
        format!("The subtitles were not saved: {why}.")
    } else {
        format!(
            "The subtitles were not saved. {}",
            work_refusal_text(refusal, None)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refusal_words::core_refusal_text;
    use protocol::RefusalCode;
    use serde_json::json;

    #[test]
    fn every_reason_of_a_media_service_has_its_own_words() {
        let common = core_refusal_text(&Refusal::new(RefusalCode::Failed));
        for reason in [
            reasons::CACHE_HELD,
            reasons::CACHE_IN_EXPORT,
            reasons::CACHE_NOT_CLEARED,
            reasons::CAPTIONS_NONE,
            reasons::SPEECH_MODEL_MISSING,
            reasons::SPEECH_NOT_RUN,
            reasons::SPEECH_STOPPED,
            reasons::VOICE_NOT_CLEANED,
            reasons::MEDIA_NO_FILE,
            reasons::TABLE_IS_WORKBOOK,
        ] {
            let refusal = Refusal::new(RefusalCode::Failed).because(reason);
            let text = work_refusal_text(&refusal, None);
            assert!(!text.contains(common), "{reason}: {text}");
        }
    }

    /// Беда с файлом договаривает фразу: человек узнаёт и который файл, и что с ним.
    #[test]
    fn a_file_that_did_not_come_in_is_named_with_its_trouble() {
        let text = |reason: &str| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reason);
            not_imported_text(Path::new("/films/cities.csv"), &refusal)
        };
        assert_eq!(
            text(reasons::MEDIA_FILE_MISSING),
            "cities.csv was not imported: it was moved, renamed or deleted."
        );
        let large = Refusal::new(RefusalCode::Failed).because(reasons::MEDIA_FILE_TOO_LARGE);
        let large = file_trouble_text(&large.with("most", 64 * 1024 * 1024));
        assert_eq!(large, "it is larger than 64 MB");
        let stuck = text(reasons::EXECUTORS_STUCK);
        assert!(stuck.contains("disk that does not answer"), "{stuck}");
    }

    #[test]
    fn a_folder_that_cannot_hold_subtitles_is_told_in_plain_words() {
        let text = |kind: ErrorKind| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::RESULT_NOT_STORED);
            subtitles_not_saved_text(&refusal.with("why", kind.to_string()))
        };
        assert!(text(ErrorKind::PermissionDenied).ends_with("this folder is read-only."));
        assert!(text(ErrorKind::StorageFull).ends_with("the disk is full."));
        let gone = Refusal::new(RefusalCode::NotFound).because(reasons::EXPORT_NO_FOLDER);
        assert!(subtitles_not_saved_text(&gone).ends_with("this folder is not there."));
        assert!(text(ErrorKind::TimedOut).ends_with("not saved: timed out."));
        let silent = Refusal::new(RefusalCode::Failed).because(reasons::EXECUTORS_STUCK);
        let silent = subtitles_not_saved_text(&silent);
        assert!(silent.contains("disk that does not answer"), "{silent}");
    }

    /// Чего не очистить сейчас, названо теми же словами, что и на странице настроек, а рядом — что очистить можно.
    #[test]
    fn a_taken_shelf_is_named_as_in_the_settings() {
        let refusal = Refusal::new(RefusalCode::NotAllowedHere)
            .because(reasons::CACHE_IN_EXPORT)
            .with("after_export", json!([CacheKind::Cutouts]))
            .with("now", json!([CacheKind::Frames, CacheKind::Proxies]));
        assert_eq!(
            work_refusal_text(&refusal, None),
            "The export that is running needs this: Object masks. Clear it when the export ends. \
             You can clear these now: Rendered frames, Proxies."
        );
    }
}
