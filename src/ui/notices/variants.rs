//! Почему работу ветки не взять и чужую правку не отменить: отказы, где нужно назвать, что мешает.
use crate::refusal_words::core_refusal_text;
use kernel::reasons;
use protocol::{ObjectId, Place, Refusal, RefusalCode, Unit, VariantId};

/// Сколько частей назвать: у большой правки держащихся за неё бывают сотни.
const NAMED: usize = 4;

/// Почему работу не взять. `names` переводит части в имена, какими их зовёт панель.
pub(crate) fn untaken_text(
    refusal: &Refusal,
    names: impl FnOnce(&[Unit]) -> Vec<String>,
) -> String {
    if refusal.code == RefusalCode::Conflict {
        let named = listed(&names(&disputed(refusal)));
        return format!("Cannot take this: both variants changed {named}.");
    }
    if refusal.reason.as_deref() == Some(reasons::VARIANT_CANNOT_PART) {
        let named = listed(&names(&named_objects(refusal)));
        return format!("These changes do not live apart from {named}. Take them together.");
    }
    core_refusal_text(refusal).to_owned()
}

/// Почему чужую правку не отменить.
pub(crate) fn unreverted_text(
    refusal: &Refusal,
    names: impl FnOnce(&[Unit]) -> Vec<String>,
) -> String {
    if refusal.code == RefusalCode::Conflict {
        let named = listed(&names(&disputed(refusal)));
        return format!("Not undone: later changes stand on it in {named}.");
    }
    core_refusal_text(refusal).to_owned()
}

fn disputed(refusal: &Refusal) -> Vec<Unit> {
    let units = refusal.conflicts.iter().map(|conflict| Unit {
        object: conflict.object.clone(),
        place: conflict.place.clone(),
        part: conflict.part.clone(),
    });
    units.collect()
}

/// Объекты, без которых выбранного не взять: ядро называет их в подробностях отказа.
fn named_objects(refusal: &Refusal) -> Vec<Unit> {
    let list = refusal.details.get("because_of");
    let list = list.and_then(|list| list.as_array()).into_iter().flatten();
    let objects = list.filter_map(|name| name.as_str()?.parse::<ObjectId>().ok());
    let units = objects.map(|object| Unit {
        object,
        place: Place::root(VariantId::MAIN),
        part: None,
    });
    units.collect()
}

fn listed(names: &[String]) -> String {
    if names.is_empty() {
        return "the same thing".to_owned();
    }
    let shown = names.iter().take(NAMED).cloned().collect::<Vec<_>>();
    let rest = names.len() - shown.len();
    if rest > 0 {
        format!("{} and {rest} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Conflict, Dispute};

    fn conflict(clip: u64) -> Conflict {
        Conflict {
            object: ObjectId::Clip(clip),
            place: Place::root(VariantId::MAIN),
            part: Some("look.opacity".to_owned()),
            why: Dispute::Written,
            rule: None,
            because_of: None,
            base: None,
            current: None,
            proposed: None,
            changed: None,
        }
    }

    fn plain(units: &[Unit]) -> Vec<String> {
        units.iter().map(|unit| unit.object.to_string()).collect()
    }

    #[test]
    fn a_conflict_names_what_stands_in_the_way() {
        let mut refusal = Refusal::new(RefusalCode::Conflict);
        refusal.conflicts = (1..=6).map(conflict).collect();
        let told = unreverted_text(&refusal, plain);
        let expected =
            "Not undone: later changes stand on it in clip:1, clip:2, clip:3, clip:4 and 2 more.";
        assert_eq!(told, expected);
        let told = untaken_text(&Refusal::new(RefusalCode::Conflict), plain);
        assert_eq!(
            told,
            "Cannot take this: both variants changed the same thing."
        );
    }

    #[test]
    fn a_change_that_cannot_part_names_its_company() {
        let refusal = Refusal::new(RefusalCode::NotAllowedHere)
            .because(reasons::VARIANT_CANNOT_PART)
            .with("because_of", vec!["track:7"]);
        let told = untaken_text(&refusal, plain);
        assert!(told.contains("apart from track:7"), "{told}");
    }
}
