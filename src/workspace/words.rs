//! Беда с файлом настроек словами: одними и теми же в окне и в терминале службы.
use super::WorkspaceError;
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
        WorkspaceError::Malformed {
            line,
            column,
            message,
        } => format!(
            "The settings file is damaged at {line}:{column}: {}. It is left as it is; your changes are saved \
             once it is repaired.",
            message.trim_end()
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

const fn io_error_text(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotFound => "file not found",
        ErrorKind::PermissionDenied => "permission denied",
        ErrorKind::IsADirectory => "path is a directory",
        ErrorKind::StorageFull => "no space left",
        ErrorKind::ResourceBusy => "another program holds it",
        _ => "input/output error",
    }
}
