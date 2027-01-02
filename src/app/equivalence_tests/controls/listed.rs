//! Списки исключений: имя, табуляция, причина. Причину читает человек, а имя — проверка. Звёздочка в имени стоит вместо любых слов: у каждой ручки своя кнопка связи, а причина
//! у всех одна.
use std::collections::BTreeMap;

pub(super) struct Listed(BTreeMap<String, String>);

impl Listed {
    pub(super) fn of(text: &str) -> Self {
        let mut rows = BTreeMap::new();
        for line in text.lines() {
            let (name, reason) = line.split_once('\t').expect("имя, табуляция, причина");
            assert!(!reason.trim().is_empty(), "{name}: причина не названа");
            let before = rows.insert(name.to_owned(), reason.to_owned());
            assert!(before.is_none(), "{name}: названо дважды");
        }
        Self(rows)
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.0.contains_key(name) || self.0.keys().any(|own| covers(own, name))
    }

    /// Строки, под которые не подходит ни одно из имён.
    pub(super) fn idle<'a>(
        &'a self,
        names: impl Iterator<Item = &'a String> + Clone,
    ) -> Vec<&'a String> {
        let keys = self.0.keys();
        keys.filter(|own| !names.clone().any(|name| *own == name || covers(own, name)))
            .collect()
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}

/// Подходит ли имя под строку со звёздочкой.
fn covers(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let (first, Some(last)) = (parts.next().unwrap_or_default(), parts.next_back()) else {
        return false;
    };
    let Some(mut rest) = name
        .strip_prefix(first)
        .and_then(|own| own.strip_suffix(last))
    else {
        return false;
    };
    parts.all(|part| match rest.find(part) {
        Some(at) => {
            rest = &rest[at + part.len()..];
            true
        }
        None => false,
    })
}

#[test]
fn a_star_stands_for_any_words() {
    assert!(covers(
        "Hide * settings [*]",
        "Hide Look settings [key.set]"
    ));
    assert!(covers("Close the link of *", "Close the link of Fill"));
    assert!(!covers(
        "Hide * settings [*]",
        "Show Look settings [key.set]"
    ));
    assert!(
        !covers("Hide Look settings", "Hide Look settings"),
        "без звёздочки это просто имя"
    );
    assert!(
        !covers("ab*ba", "aba"),
        "начало и конец не делят одну букву"
    );
}
