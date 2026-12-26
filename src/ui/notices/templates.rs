//! Слова о шаблонах: сохранены, приняты, обновлены.
use super::load_error_text;
use crate::{
    project_file::LoadError,
    template_shelf::{TemplateProblem, TemplateTrouble},
};
use std::path::Path;

pub(crate) const NO_TEMPLATES: &str = "Templates cannot be kept on this computer.";
pub(crate) const TEMPLATE_GONE: &str = "The template is no longer there.";
pub(crate) const TEMPLATE_UNREADABLE: &str = "The template cannot be used. Its tile tells why.";
pub(crate) const TEMPLATE_REMOVED: &str =
    "The template is in the Removed folder now. Graphics made from it stay.";

/// Почему монтаж внутри шаблона не читается.
pub(crate) fn template_load_error(error: &LoadError) -> String {
    match error {
        LoadError::UnsupportedVersion { .. } => "it was made by a newer version".to_owned(),
        error => load_error_text(error),
    }
}

pub(crate) fn template_problem_text(problem: &TemplateProblem) -> String {
    match problem {
        TemplateProblem::Montage(error) => template_load_error(error),
        TemplateProblem::File(reason) => reason.clone(),
    }
}

/// Подсказка плитки: что не так с шаблоном.
pub(crate) fn template_trouble_text(trouble: TemplateTrouble<'_>) -> String {
    match trouble {
        TemplateTrouble::Unusable(problem) => {
            format!("It cannot be used: {}.", template_problem_text(problem))
        }
        TemplateTrouble::FontsMissing(fonts) => format!(
            "Fonts missing on this computer: {}. Their license does not let a template carry them.",
            fonts.join(", ")
        ),
    }
}

pub(crate) fn template_saved(name: &str, left_fonts: &[String]) -> String {
    let saved = format!("“{name}” is in My templates.");
    if left_fonts.is_empty() {
        return saved;
    }
    let fonts = left_fonts.join(", ");
    format!("{saved} Fonts not included, their license does not allow it: {fonts}.")
}

pub(crate) fn template_not_saved(problem: &str) -> String {
    format!("The template was not saved: {problem}.")
}

pub(crate) fn template_imported(name: &str) -> String {
    format!("“{name}” is in My templates.")
}

pub(crate) fn template_not_imported(file: &Path, problem: &str) -> String {
    let name = file.file_name().unwrap_or(file.as_os_str());
    format!("{} was not imported: {problem}.", name.to_string_lossy())
}

pub(crate) fn template_not_changed(problem: &str) -> String {
    format!("The template file could not be changed: {problem}.")
}

pub(crate) fn templates_unreadable(problem: &str) -> String {
    format!("The templates folder cannot be read: {problem}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tile_tells_what_is_wrong_with_a_template() {
        let text = |problem| template_trouble_text(TemplateTrouble::Unusable(&problem));
        assert_eq!(
            text(TemplateProblem::File("it is not a template".to_owned())),
            "It cannot be used: it is not a template."
        );
        let newer = LoadError::UnsupportedVersion {
            found: 900,
            supported: 50,
        };
        assert_eq!(
            text(TemplateProblem::Montage(newer)),
            "It cannot be used: it was made by a newer version."
        );
        let fonts = ["Onest".to_owned(), "Lora".to_owned()];
        assert_eq!(
            template_trouble_text(TemplateTrouble::FontsMissing(&fonts)),
            "Fonts missing on this computer: Onest, Lora. Their license does not let a template carry them."
        );
    }
}
