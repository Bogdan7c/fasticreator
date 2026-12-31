//! Настройки для отчёта о беде: от них зависит, что программа посчитала. Закрытое ото всех, кроме владельца, сюда не попадает
//! вовсе, а слова и пути человека помечены: без его согласия они в отчёт не уйдут.
use super::{WorkspaceSettings, registry};
use crate::{
    black_box::SettingFact,
    preferences::{described::Audience, kind::Kind, tree::tree_of},
};
use serde_json::Value;

/// Каждая открытая настройка со своим нынешним значением. Личное значение названо дважды: само — помеченным, а рядом — что оно
/// изменено.
pub fn facts_for_report(settings: &WorkspaceSettings) -> Vec<SettingFact> {
    let tree = tree_of(settings);
    let open = registry::settings().iter().filter(|own| !own.is_closed());
    let mut facts = Vec::new();
    for setting in open {
        let value = setting.value_in(&tree);
        let is_usual = value == setting.usual();
        let is_place = matches!(setting.field.how.audience, Audience::Place(_));
        let is_private = !is_usual && (is_place || has_own_words(&setting.field.kind(), value));
        let fact = |value: String, is_private| SettingFact {
            name: setting.name.clone(),
            value,
            is_private,
        };
        if is_private {
            facts.push(fact(
                "changed, its own words are left out".to_owned(),
                false,
            ));
        }
        facts.push(fact(value.to_string(), is_private));
    }
    facts
}

/// Есть ли в значении строка, которую не программа придумала. Незнакомый вид считается личным.
fn has_own_words(kind: &Kind, value: &Value) -> bool {
    match (kind, value) {
        (_, Value::Null | Value::Bool(_) | Value::Number(_)) => false,
        (Kind::Maybe(of), _) => has_own_words(of, value),
        (Kind::List { of, .. }, Value::Array(list)) => {
            list.iter().any(|value| has_own_words(of, value))
        }
        (Kind::Table(fields), Value::Object(table)) => table.iter().any(|(name, value)| {
            let known = fields.iter().find(|(own, _)| own == name);
            known.is_none_or(|(_, kind)| has_own_words(kind, value))
        }),
        (Kind::OneOf(words), Value::String(word)) => !words.iter().any(|(own, _)| own == word),
        (Kind::OneOf(words), Value::Object(table)) => table.iter().any(|(name, value)| {
            let known = words.iter().find(|(own, _)| own == name);
            let carried = known.and_then(|(_, carried)| carried.as_ref());
            carried.is_none_or(|kind| has_own_words(kind, value))
        }),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(facts: &[SettingFact], name: &str) -> Vec<(String, bool)> {
        let own = facts.iter().filter(|fact| fact.name == name);
        own.map(|fact| (fact.value.clone(), fact.is_private))
            .collect()
    }

    #[test]
    fn numbers_and_words_of_the_program_are_told_and_words_of_the_person_are_marked() {
        let mut settings = WorkspaceSettings {
            matter_seconds: 7.0,
            favorite_effects: vec!["my-secret".to_owned()],
            speech_model: Some("whisper".to_owned()),
            ..WorkspaceSettings::default()
        };
        settings.storage.folder = Some("/home/someone/cache".into());
        let facts = facts_for_report(&settings);
        assert_eq!(told(&facts, "matter.seconds"), [("7.0".to_owned(), false)]);
        for name in ["library.favorite_effects", "storage.folder"] {
            let [(plain, false), (_, true)] = &told(&facts, name)[..] else {
                panic!("{name}: {:?}", told(&facts, name));
            };
            assert!(!plain.contains("secret") && !plain.contains("home"));
        }
        let open = facts.iter().filter(|fact| !fact.is_private);
        let open: String = open.map(|fact| fact.value.as_str()).collect();
        assert!(!open.contains("secret") && !open.contains("home"), "{open}");
        // Закрытого здесь нет ни в каком виде.
        for closed in ["speech.model", "black_box", "door", "clients"] {
            assert!(told(&facts, closed).is_empty(), "{closed}");
        }
        assert!(!facts.iter().any(|fact| fact.value.contains("whisper")));
        // Обычное значение личным не бывает.
        let usual = facts_for_report(&WorkspaceSettings::default());
        assert!(!usual.iter().any(|fact| fact.is_private));
    }
}
