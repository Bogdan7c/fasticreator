//! Беда с файлом настроек словами: одними и теми же в окне и в терминале службы.
use super::{WorkspaceError, home::LastWrite};
use crate::session::project::Lifetime;
use std::io::ErrorKind;

/// Что случилось и что будет с переменами. Файл, которого программа не поняла, она не трогает, и об этом сказано прямо.
pub fn complaint_text(error: &WorkspaceError) -> String {
    match error {
        WorkspaceError::NoLocation => {
            "Settings will not be saved: no system config directory is available.".to_owned()
        }
        WorkspaceError::Read { path, kind } => format!(
            "Settings were not read ({}): {}.",
            path.display(),
            io_error_text(*kind)
        ),
        WorkspaceError::Malformed { line, .. } => format!(
            "The settings file has a mistake on line {line}. It is left as it is; your changes are saved once it is \
             fixed."
        ),
        WorkspaceError::LinkLeadsNowhere { to, .. } => format!(
            "The settings file is a link to {}, and nothing is there. The link is left as it is; your changes are \
             saved once the file is back.",
            to.display()
        ),
        WorkspaceError::UnsupportedVersion { found, supported } => format!(
            "The settings file has version {found}, and this build reads up to {supported}. It is left as it is; \
             your changes last until you close the program."
        ),
        WorkspaceError::Skipped {
            unknown,
            impossible,
        } => {
            let named = |what: &str, keys: &[String]| {
                (!keys.is_empty()).then(|| format!("{what}: {}.", keys.join(", ")))
            };
            let unknown = named("Unknown settings were skipped", unknown);
            let impossible = named("Impossible values were skipped", impossible);
            let told: Vec<_> = unknown.into_iter().chain(impossible).collect();
            told.join(" ")
        }
        WorkspaceError::Write { path, kind } => format!(
            "Settings were not saved ({}): {}.",
            path.display(),
            io_error_text(*kind)
        ),
    }
}

/// Слова разборщика и точное место: человеку они нужны, только когда он сам полезет в файл.
pub fn complaint_detail(error: &WorkspaceError) -> Option<String> {
    match error {
        WorkspaceError::Malformed {
            line,
            column,
            message,
        } => Some(format!("{line}:{column}: {}", message.trim_end())),
        _ => None,
    }
}

/// То же для терминала: подсказок в нём нет, и всё идёт одной строкой.
pub fn complaint_line(error: &WorkspaceError) -> String {
    let text = complaint_text(error);
    match complaint_detail(error) {
        Some(detail) => format!("{text} ({detail})"),
        None => text,
    }
}

/// Перемены прошлого запуска, которых файл тогда не принял.
pub const BROUGHT_BACK: &str =
    "Your last changes to the settings were not saved when the editor closed. They are back now.";

/// Чем кончилась последняя запись. `None` — всё в файле, и говорить не о чем.
pub(super) fn last_write_text(last: &LastWrite) -> Option<String> {
    let (why, place) = match last {
        LastWrite::InFile => return None,
        LastWrite::Aside { why, note, lives } => {
            let until = match lives {
                Lifetime::Lasting => "The next start brings them back",
                Lifetime::UntilRestart => "They last only until the computer restarts",
            };
            let place = format!("The last changes are kept in {}. {until}.", note.display());
            (why, place)
        }
        LastWrite::Nowhere { why } => (why, "The last changes are lost.".to_owned()),
    };
    Some(format!("{} {place}", complaint_line(why)))
}

const fn io_error_text(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "file not found",
        ErrorKind::PermissionDenied => "permission denied",
        ErrorKind::IsADirectory => "path is a directory",
        ErrorKind::StorageFull => "no space left",
        ErrorKind::ResourceBusy => "another program holds it",
        ErrorKind::TimedOut => "the disk does not answer",
        _ => "input/output error",
    }
}
