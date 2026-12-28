//! Слова о работе, которой не место в своём файле.
use std::path::PathBuf;

pub const CHANGED_OUTSIDE_TITLE: &str = "This file was changed by another program.";
/// Чего стоит каждый ответ: два из трёх оставляют чью-то работу.
pub const CHANGED_OUTSIDE_QUESTION: &str = "Save your version under another name, replace the changed file with it, \
     or open the changed file and leave your version behind.";
pub const SAVE_AS: &str = "Save as\u{2026}";
pub const REPLACE_FILE: &str = "Replace it";
pub const OPEN_THAT_VERSION: &str = "Open that version";

pub const OPEN_ELSEWHERE_TITLE: &str = "This project is already open in another window.";
pub const OPEN_ELSEWHERE_QUESTION: &str =
    "That window saves the file. Your changes can be saved under another name.";

pub const KEPT_COPY_TITLE: &str = "Fasticreator kept a copy of your unsaved work.";
pub const OPEN_COPY: &str = "Open";
pub const SHOW_IN_FOLDER: &str = "Show in folder";

/// Какие это копии. Открывают первую, самую свежую.
pub fn kept_copy_text(copies: &[PathBuf]) -> String {
    let name = |copy: &PathBuf| {
        let stem = copy.file_stem().unwrap_or_default();
        format!("\u{201c}{}\u{201d}", stem.display())
    };
    match copies {
        [] => String::new(),
        [only] => name(only),
        [newest, older @ ..] => {
            let (count, noun) = match older.len() {
                1 => ("one".to_owned(), "copy"),
                count => (count.to_string(), "copies"),
            };
            format!(
                "{} is the latest, and {count} older {noun} in the folder.",
                name(newest)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_named_by_their_projects() {
        let copies = [
            "/x/Trip 2.fcreator",
            "/x/Trip.fcreator",
            "/x/Untitled.fcreator",
        ];
        let copies = copies.map(PathBuf::from);
        assert_eq!(kept_copy_text(&copies[..1]), "\u{201c}Trip 2\u{201d}");
        assert_eq!(
            kept_copy_text(&copies[..2]),
            "\u{201c}Trip 2\u{201d} is the latest, and one older copy in the folder."
        );
        assert_eq!(
            kept_copy_text(&copies),
            "\u{201c}Trip 2\u{201d} is the latest, and 2 older copies in the folder."
        );
    }
}
