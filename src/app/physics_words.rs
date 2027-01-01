//! Слова о том, кому ещё нужна сохранённая физика. В отказе службы только номера: имена веток, форматов и видов знает окно.
use super::EditorApp;
use crate::{model::project::SequenceId, ui::variants::MAIN};
use kernel::reasons;
use operations::place_of;
use protocol::{Place, Refusal};
use serde::de::DeserializeOwned;

/// Столько хозяев называют по именам. Не настройка: длиннее строка инспектора всё равно не читается.
const NAMED_AT_MOST: usize = 3;

impl EditorApp {
    pub(super) fn physics_trouble_text(&self, refusal: &Refusal) -> String {
        if refusal.reason.as_deref() != Some(reasons::PHYSICS_NEEDED_ELSEWHERE) {
            return self.controller.refusal_text(refusal);
        }
        let places = listed::<Place>(refusal, "places").into_iter();
        let mut needing: Vec<String> = Vec::new();
        for name in places.map(|place| self.place_in_words(&place)) {
            if !needing.contains(&name) {
                needing.push(name);
            }
        }
        let projects = listed::<String>(refusal, "projects").into_iter();
        let own = self.controller.home().path();
        let own = own.as_deref().and_then(|path| path.file_name()?.to_str());
        needing.extend(projects.map(|name| match own == Some(&name) {
            true => "the project another window has saved to this file".to_owned(),
            false => format!("the project “{name}” next to this one"),
        }));
        told(&needing)
    }

    /// Ветка названа, если она другая; в своей называют то, чем отличается место.
    fn place_in_words(&self, place: &Place) -> String {
        if place.variant != self.controller.variant() {
            let known = self.controller.variants().iter();
            let mut known = known.filter(|own| own.id == place.variant);
            let name = known.next().and_then(|own| own.name.as_deref());
            return format!("the variant “{}”", name.unwrap_or(MAIN));
        }
        let document = self.controller.stored_document();
        let Ok(place) = place_of(place) else {
            return "another place of this project".to_owned();
        };
        let mut formats = document.formats().iter();
        if let Some(format) = formats.find(|own| Some(own.id()) == place.format) {
            return format!("the format “{}”", format.name());
        }
        let SequenceId::Compound(compound) = place.sequence else {
            return "the main format".to_owned();
        };
        let Some(graphic) = document.compound(compound) else {
            return "another graphic".to_owned();
        };
        let mut looks = graphic.looks().iter();
        match looks.find(|own| Some(own.id()) == place.look) {
            Some(look) => format!("the look “{}” of “{}”", look.name(), graphic.name()),
            None => format!("the graphic “{}”", graphic.name()),
        }
    }
}

fn listed<Item: DeserializeOwned>(refusal: &Refusal, name: &str) -> Vec<Item> {
    let listed = refusal.details.get(name).cloned().unwrap_or_default();
    serde_json::from_value(listed).unwrap_or_default()
}

fn told(needing: &[String]) -> String {
    let (named, rest) = needing.split_at(needing.len().min(NAMED_AT_MOST));
    let mut names = named.to_vec();
    if !rest.is_empty() {
        names.push(format!("{} more", rest.len()));
    }
    let verb = if needing.len() == 1 { "uses" } else { "use" };
    let names = match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, before)) => format!("{} and {last}", before.join(", ")),
        None => "something else in this project".to_owned(),
    };
    let mut text = format!("{names} {verb} the same kept physics");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Один, двое и целая толпа: строка остаётся короткой и называет, кого смогла.
    #[test]
    fn those_who_need_it_are_named() {
        let all: Vec<String> = [
            "the variant “A”",
            "the format “B”",
            "the look “C” of “D”",
            "E",
            "F",
        ]
        .map(str::to_owned)
        .into();
        assert_eq!(
            told(&all[..1]),
            "The variant “A” uses the same kept physics"
        );
        assert_eq!(
            told(&all[..2]),
            "The variant “A” and the format “B” use the same kept physics"
        );
        assert!(told(&all).contains("“C” of “D” and 2 more use"));
    }
}
