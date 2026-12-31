//! Отказы служб о файлах, звуке и речи словами.
use super::works::work_refusal_text;
use kernel::reasons;
use protocol::{Refusal, Value};
use std::io::ErrorKind;

/// Слова к причине, если она отсюда.
pub(super) fn words_for(reason: &str) -> Option<&'static str> {
    Some(match reason {
        reasons::CAPTIONS_NONE => "There are no visible subtitles here.",
        _ => return None,
    })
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

    #[test]
    fn every_reason_of_a_media_service_has_its_own_words() {
        let common = core_refusal_text(&Refusal::new(RefusalCode::Failed));
        let reason = reasons::CAPTIONS_NONE;
        let refusal = Refusal::new(RefusalCode::Failed).because(reason);
        let text = work_refusal_text(&refusal, None);
        assert!(!text.contains(common), "{reason}: {text}");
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
}
