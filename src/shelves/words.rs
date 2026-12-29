//! Что случилось с полкой — словами: одними и теми же в окне и в терминале службы.
use super::order::{NotDone, WrongFile};
use crate::{
    lut_file::LutFileError, project_file::LoadError, refusal_words::load_error_text,
    template_shelf::TemplateProblem,
};
use color::LutError;
use std::{io::ErrorKind, path::Path};

/// Почему просьбу не исполнили или полку не прочли. Файл, которого программа не поняла, она не трогает, и об этом сказано прямо.
pub fn not_done(why: &NotDone) -> String {
    match why {
        NotDone::BadName => "Give it a name.".to_owned(),
        NotDone::NotThere(item) => format!("“{}” is no longer there.", item.name),
        NotDone::Taken(item) => format!(
            "“{}” is taken: something else already has this name. It is left as it is; choose another name.",
            item.name
        ),
        NotDone::MovedOn { item, .. } => format!(
            "“{}” was just changed by another program and is left as it is. Do it again if you still want to.",
            item.name
        ),
        NotDone::Cannot => "This cannot be done here.".to_owned(),
        NotDone::NothingToTake => "There is nothing to save here.".to_owned(),
        NotDone::Damaged { path, .. } | NotDone::NotRead { path, .. } => format!(
            "{} could not be read, so it was left as it is.",
            path.display()
        ),
        NotDone::NotWritten { why, .. } | NotDone::NotPacked(why) => {
            format!("Could not save: {why}.")
        }
        NotDone::Nowhere => "There is no folder to keep it in on this computer.".to_owned(),
        NotDone::WrongFile { file, why } => wrong_file(file, why),
        NotDone::Ending => "The program is closing.".to_owned(),
        NotDone::Broken => {
            "Something went wrong inside the program, and this was not done.".to_owned()
        }
    }
}

fn wrong_file(file: &Path, why: &WrongFile) -> String {
    let name = name_of(file);
    match why {
        WrongFile::Unreadable(reason) => format!("Could not read {name}: {reason}"),
        WrongFile::NotAFont => format!("{name} is not a font."),
        WrongFile::Table(error) => lut_error(error),
        WrongFile::Template(problem) => {
            format!("{name} was not imported: {}.", template_problem(problem))
        }
        WrongFile::Effect(problem) => format!("The effect could not be used: {problem}."),
    }
}

/// Почему файл не годится как таблица цвета.
pub(crate) fn lut_error(error: &LutFileError) -> String {
    let (LutFileError::Unreadable { path, .. } | LutFileError::Unusable { path, .. }) = error;
    let name = name_of(path);
    match error {
        LutFileError::Unreadable { kind, .. } => match kind {
            ErrorKind::FileTooLarge => format!("{name} is too big for a LUT."),
            _ => format!("{name} could not be read."),
        },
        LutFileError::Unusable { reason, .. } => match reason {
            LutError::NoTable => format!("{name} is not a color lookup table."),
            LutError::WrongSize(size) => {
                format!("{name}: a table of size {size} is not supported.")
            }
            LutError::BadLine(line) => format!("{name} is damaged: line {line} is not clear."),
            LutError::WrongCount { .. } | LutError::WrongRange | LutError::NotFinite => {
                format!("{name} is damaged: the table is not complete.")
            }
        },
    }
}

/// Почему монтаж внутри шаблона не читается.
pub(crate) fn template_load_error(error: &LoadError) -> String {
    match error {
        LoadError::UnsupportedVersion { .. } => "it was made by a newer version".to_owned(),
        error => load_error_text(error),
    }
}

pub(crate) fn template_problem(problem: &TemplateProblem) -> String {
    match problem {
        TemplateProblem::Montage(error) => template_load_error(error),
        TemplateProblem::File(reason) => reason.clone(),
    }
}

fn name_of(file: &Path) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    name.to_string_lossy().into_owned()
}
