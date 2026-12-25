//! Набираемая формула: текст, ссылки и место, куда встанет следующее слово.
//!
//! В документ уходит только понятная формула. Недописанная живёт здесь, а ручка тем временем держится
//! прежней.
use crate::model::{
    lead::{FormulaLink, KnobAddress, LeadFormula},
    project::Project,
};
use egui::{Id, Ui};
use formula::{Mistake, MistakeKind};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Draft {
    pub(super) reader: KnobAddress,
    pub(super) text: String,
    pub(super) links: Vec<FormulaLink>,
    /// Выделенное в поле, в байтах: туда встают выбранные ручки и функции.
    pub(super) selected: Range<usize>,
    /// Полю пора отдать клавиатуру и показать в нём `selected`.
    pub(super) wants_focus: bool,
    /// Формула, которая сейчас должна быть в документе. Другая там — значит, правку отменили или клипы
    /// разрезали, и набранное уже не к месту.
    kept: LeadFormula,
}

/// Чем закончилась проверка набранного.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Verdict {
    /// В документе уже это.
    Same,
    /// Годится: пора отправить в документ.
    Ready(LeadFormula),
    /// Не годится: в тексте ошибка или ссылка ведёт по кругу.
    Wrong(Mistake),
}

fn draft_id() -> Id {
    Id::new("formula-draft")
}

impl Draft {
    /// Формула открыта впервые: слово `value` выделено, и первая же буква его заменит.
    pub(super) fn first(reader: KnobAddress, formula: &LeadFormula) -> Self {
        Self {
            selected: 0..formula.text().len(),
            wants_focus: true,
            ..Self::of(reader, formula)
        }
    }

    fn of(reader: KnobAddress, formula: &LeadFormula) -> Self {
        let end = formula.text().len();
        Self {
            reader,
            text: formula.text().to_owned(),
            links: formula.links().to_vec(),
            selected: end..end,
            wants_focus: false,
            kept: formula.clone(),
        }
    }

    /// Начатое раньше или то, что лежит в документе.
    pub(super) fn resumed(ui: &Ui, reader: KnobAddress, formula: &LeadFormula) -> Self {
        Self::stored(ui)
            .filter(|draft| draft.reader == reader && draft.kept == *formula)
            .unwrap_or_else(|| Self::of(reader, formula))
    }

    pub(super) fn stored(ui: &Ui) -> Option<Self> {
        ui.data(|kept| kept.get_temp(draft_id()))
    }

    pub(super) fn store(self, ui: &Ui) {
        ui.data_mut(|kept| kept.insert_temp(draft_id(), self));
    }

    /// Ставит слово вместо выделенного, не слипаясь с соседними, и выделяет в нём `then`.
    pub(super) fn insert(&mut self, word: &str, then: Range<usize>) {
        let place = self.selected.clone();
        let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
        let (before, after) = (&self.text[..place.start], &self.text[place.end..]);
        let touches_before = before.chars().next_back().is_some_and(is_part);
        let touches_after = after.chars().next().is_some_and(is_part);
        let lead = if touches_before { " " } else { "" };
        let tail = if touches_after { " " } else { "" };
        self.text = format!("{before}{lead}{word}{tail}{after}");
        let start = place.start + lead.len();
        self.selected = start + then.start..start + then.end;
        self.wants_focus = true;
    }

    /// Ссылается на выбранную ручку. `instead` — имя ссылки, которой нашли другую ручку: текст тогда прежний.
    pub(super) fn link(&mut self, document: &Project, source: KnobAddress, instead: Option<&str>) {
        let known = instead.and_then(|name| self.links.iter_mut().find(|link| link.name == name));
        if let Some(known) = known {
            if let Some(found) = document.formula_link(source, &[]) {
                known.kind = found.kind;
                known.pieces = found.pieces;
            }
            return;
        }
        let Some(link) = document.formula_link(source, &self.links) else {
            return;
        };
        let name = link.name.clone();
        if !self.links.contains(&link) {
            self.links.push(link);
        }
        let end = name.len();
        self.insert(&name, end..end);
    }

    /// Что из набранного вышло. Ручки того же клипа, названные по имени, связываются сами.
    pub(super) fn judge(&mut self, document: &Project) -> Verdict {
        self.links = document.links_by_name(self.reader, &self.text, &self.links);
        if self.text == self.kept.text() && self.links == self.kept.links() {
            return match self.kept.mistake() {
                Some(mistake) => Verdict::Wrong(mistake.clone()),
                None => Verdict::Same,
            };
        }
        let made = self.kept.rewritten(self.text.clone(), self.links.clone());
        if let Some(mistake) = made.mistake() {
            return Verdict::Wrong(self.advised(document, mistake.clone()));
        }
        if made.text() == self.kept.text() && made.links() == self.kept.links() {
            return Verdict::Same;
        }
        if let Some(link) = document.unusable_link(self.reader, &made) {
            let trouble = if link.pieces.is_empty() {
                format!("{} is gone. Link it to another control", link.name)
            } else {
                format!("{} already depends on this control", link.name)
            };
            return Verdict::Wrong(Mistake::new(place_of(&self.text, &link.name), trouble));
        }
        self.kept = made.clone();
        self.links = made.links().to_vec();
        Verdict::Ready(made)
    }
}

impl Draft {
    /// Имени формула не знает, но у клипа может быть ручка, которую звали похоже.
    fn advised(&self, document: &Project, mistake: Mistake) -> Mistake {
        let word = self.text.get(mistake.at.clone()).unwrap_or_default();
        if mistake.kind != MistakeKind::UnknownName {
            return mistake;
        }
        let names = document.link_names(self.reader);
        let advice = formula::similar(word, names.iter().map(String::as_str));
        let advice = match advice {
            Some(name) => format!("{}. Did you mean “{name}”?", mistake.text),
            None => format!("{}. Use another control to link one", mistake.text),
        };
        Mistake::new(mistake.at, advice)
    }
}

/// Где в тексте стоит это имя: целым словом, а не частью другого.
fn place_of(text: &str, name: &str) -> Range<usize> {
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    let whole = text.match_indices(name).find(|(start, _)| {
        let before = text[..*start].chars().next_back();
        let after = text[start + name.len()..].chars().next();
        !before.is_some_and(is_part) && !after.is_some_and(is_part)
    });
    whole.map_or(0..text.len(), |(start, _)| start..start + name.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
    };
    use formula::Kind;

    fn draft(text: &str, selected: Range<usize>) -> Draft {
        let reader = KnobAddress {
            clip: ClipId::from_value(1),
            knob: KeyframeParameter::Style(StyleParameter::Scale),
        };
        let formula = LeadFormula::new(text.to_owned(), 0, Kind::Number, Vec::new());
        Draft {
            selected,
            ..Draft::of(reader, &formula)
        }
    }

    #[test]
    fn a_word_replaces_the_selection_and_keeps_its_distance() {
        let mut first = draft("value", 0..5);
        first.insert("Scale", 5..5);
        assert_eq!(
            (first.text.as_str(), first.selected.clone()),
            ("Scale", 5..5)
        );
        first.text = "2 * time".to_owned();
        first.selected = 8..8;
        first.insert("Поворот", 0..14);
        assert_eq!(first.text, "2 * time Поворот");
        assert_eq!(&first.text[first.selected], "Поворот");
        let mut inside = draft("max(1, 2)", 4..4);
        inside.insert("Scale", 5..5);
        assert_eq!(inside.text, "max(Scale 1, 2)");
    }

    #[test]
    fn a_name_is_found_only_as_a_whole_word() {
        assert_eq!(place_of("Scale2 + Scale", "Scale"), 9..14);
        assert_eq!(place_of("nothing", "Scale"), 0..7);
    }
}
