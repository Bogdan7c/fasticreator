//! Что говорится о графике из файлов SVG.
use crate::{drawings::Skipped, model::drawing::DrawingUpdate};
use std::{collections::BTreeSet, path::Path};

pub(crate) const NO_DRAWINGS: &str = "SVG files cannot be read right now. Restart the editor.";

/// Чего нет в редакторе, словами из программ для рисования.
const fn skipped_word(kind: Skipped) -> &'static str {
    match kind {
        Skipped::Text => "text",
        Skipped::Pictures => "photos",
        Skipped::Effects => "blurs and other filters",
        Skipped::Masks => "masks",
        Skipped::Patterns => "patterns",
        Skipped::Gradients => "off-center gradients",
        Skipped::Blending => "blend modes",
        Skipped::Movement => "animation",
        Skipped::Scripts => "scripts",
    }
}

/// «one», «one and two», «one, two and three».
fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Рисунок ввезён. Обо всём, что в нём теперь не так, как в файле, сказано сразу.
pub(crate) fn drawing_added(
    name: &str,
    skipped: &BTreeSet<Skipped>,
    replaced_fonts: &BTreeSet<String>,
) -> String {
    let words: Vec<_> = skipped.iter().copied().map(skipped_word).collect();
    let mut text = format!("{name} is in Graphics.");
    if !words.is_empty() {
        let words = listed(&words);
        text.push_str(&format!(" Not supported and left out: {words}."));
    }
    if !replaced_fonts.is_empty() {
        let fonts: Vec<_> = replaced_fonts.iter().map(String::as_str).collect();
        let fonts = listed(&fonts);
        text.push_str(&format!(" Not installed, so replaced: {fonts}."));
    }
    if words.is_empty() && replaced_fonts.is_empty() {
        text.push_str(" Click it to put it on the timeline.");
    }
    text
}

pub(crate) fn unreadable_drawing(path: &Path, problem: &str) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{} was not imported: {problem}.", name.to_string_lossy())
}

pub(crate) fn drawing_updated(name: &str, update: &DrawingUpdate) -> String {
    let DrawingUpdate {
        added,
        removed,
        orphans,
    } = update;
    let parts = |count: usize| if count == 1 { "part" } else { "parts" };
    let mut text = format!("{name} updated from its file");
    if *added > 0 {
        text.push_str(&format!(", {added} new {}", parts(*added)));
    }
    if *removed > 0 {
        text.push_str(&format!(", {removed} {} removed", parts(*removed)));
    }
    text.push('.');
    if !orphans.is_empty() {
        let names: Vec<_> = orphans.iter().map(String::as_str).collect();
        let (names, they) = (
            listed(&names),
            if orphans.len() == 1 { "it" } else { "them" },
        );
        text.push_str(&format!(
            " The file no longer has {names}, but you changed {they}, so {they} stayed."
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_left_out_is_named() {
        let clean = drawing_added("a.svg", &BTreeSet::new(), &BTreeSet::new());
        assert!(!clean.contains("Not supported"));
        let skipped = BTreeSet::from([Skipped::Scripts, Skipped::Masks, Skipped::Pictures]);
        let fonts = BTreeSet::from(["Gotham".to_owned()]);
        let both = drawing_added("a.svg", &skipped, &fonts);
        assert!(both.ends_with("so replaced: Gotham."), "{both}");
        let text = drawing_added("a.svg", &skipped, &BTreeSet::new());
        assert!(
            text.ends_with("left out: photos, masks and scripts."),
            "{text}"
        );
    }

    #[test]
    fn an_update_tells_what_it_did() {
        let quiet = drawing_updated("a.svg", &DrawingUpdate::default());
        assert_eq!(quiet, "a.svg updated from its file.");
        let update = DrawingUpdate {
            added: 1,
            removed: 2,
            orphans: vec!["Sun".into()],
        };
        let text = drawing_updated("a.svg", &update);
        assert!(text.contains("1 new part, 2 parts removed."), "{text}");
        assert!(text.contains("no longer has Sun"), "{text}");
    }
}
