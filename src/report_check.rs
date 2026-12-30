//! `fasticreator --check-report <папка>`: цел ли сохранённый отчёт о беде, читается ли и чего по нему не сказать. Ни окна, ни
//! проекта, ни видеокарты для этого не нужно, и в самой папке ничего не меняется.
//!
//! Код возврата: 0 — отчёт цел и читается, 1 — с ним что-то не так, 2 — это не отчёт или его не назвали.
use crate::black_box::checking::{check_report, told};
use recorder::OpenError;
use std::{path::Path, process::ExitCode};

pub const FLAG: &str = "--check-report";
const GOOD: u8 = 0;
const DAMAGED: u8 = 1;
const NOT_A_REPORT: u8 = 2;

pub fn run(args: &[String]) -> ExitCode {
    let [folder] = args else {
        eprintln!("{FLAG} needs one folder: the saved report.");
        return ExitCode::from(NOT_A_REPORT);
    };
    ExitCode::from(verdict(Path::new(folder)))
}

/// Проверяет отчёт, рассказывает об этом и отвечает кодом возврата.
pub(crate) fn verdict(folder: &Path) -> u8 {
    match check_report(folder) {
        Ok(checked) => {
            print!("{}", told(&checked));
            if checked.is_good() { GOOD } else { DAMAGED }
        }
        Err(error) => {
            eprintln!("{}", words_of(&error));
            // Порченая опись — беда отчёта, а не ошибка в имени папки.
            let is_damaged = matches!(error, OpenError::ManifestIsDamaged);
            if is_damaged { DAMAGED } else { NOT_A_REPORT }
        }
    }
}

fn words_of(error: &OpenError) -> String {
    match error {
        OpenError::NotAPackage => {
            "This is not a saved report, or saving it was interrupted.".to_owned()
        }
        OpenError::ManifestIsDamaged => "The list of files in this report is damaged.".to_owned(),
        OpenError::TooNew { format } => {
            format!("This report was saved by a newer editor (format {format}).")
        }
        OpenError::Storage(error) => format!("The report cannot be read: {error}"),
    }
}
