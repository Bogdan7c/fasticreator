//! Списки исключений: имя, табуляция, причина. Причину читает человек, а имя — проверка.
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
        self.0.contains_key(name)
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = (&String, &String)> {
        self.0.iter()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.keys()
    }
}
