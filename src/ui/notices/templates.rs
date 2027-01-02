//! Слова о шаблонах: сохранены, приняты, обновлены.
pub(crate) use crate::shelves::words::{template_load_error, template_problem};
use crate::{
    shelves::{NotDone, words::not_done},
    template_shelf::TemplateTrouble,
};

pub(crate) const NO_TEMPLATES: &str = "Templates cannot be kept on this computer.";
pub(crate) const TEMPLATE_GONE: &str = "The template is no longer there.";
pub(crate) const TEMPLATE_UNREADABLE: &str = "The template cannot be used. Its tile tells why.";
pub(crate) const TEMPLATE_REMOVED: &str =
    "The template is in the Removed folder now. Graphics made from it stay.";

/// Подсказка плитки: что не так с шаблоном.
pub(crate) fn template_trouble_text(trouble: TemplateTrouble<'_>) -> String {
    match trouble {
        TemplateTrouble::Unusable(problem) => {
            format!("It cannot be used: {}.", template_problem(problem))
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

pub(crate) fn template_not_saved(why: &NotDone) -> String {
    match why {
        NotDone::NotPacked(why) | NotDone::NotWritten { why, .. } => {
            format!("The template was not saved: {why}.")
        }
        NotDone::Nowhere => NO_TEMPLATES.to_owned(),
        why => not_done(why),
    }
}

pub(crate) fn template_imported(name: &str) -> String {
    format!("“{name}” is in My templates.")
}

/// Шаблон с полки не встал в проект.
pub(crate) fn template_not_placed(problem: &str) -> String {
    format!("The template was not placed: {problem}.")
}

pub(crate) fn template_not_changed(why: &NotDone) -> String {
    match why {
        NotDone::NotWritten { why, .. } => {
            format!("The template file could not be changed: {why}.")
        }
        why => not_done(why),
    }
}

pub(crate) fn folder_not_made(why: &NotDone) -> String {
    match why {
        NotDone::NotWritten { why, .. } => {
            format!("The templates folder could not be made: {why}.")
        }
        why => not_done(why),
    }
}

pub(crate) fn templates_unreadable(problem: &str) -> String {
    format!("The templates folder cannot be read: {problem}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project_file::LoadError, template_shelf::TemplateProblem};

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
