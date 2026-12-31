//! Номера, которые у каждого прогона свои: версии, операции, клиенты, личность проекта. Их не выбрасывают, а переводят в
//! порядковые по первому появлению: кто на что ссылается в событиях и в истории, так и остаётся видно.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Имя поля и то, чьи в нём номера.
const NUMBERED: [(&str, &str); 8] = [
    ("revision", "версия"),
    ("operation", "операция"),
    ("undone", "операция"),
    ("waited", "операция"),
    ("client", "клиент"),
    ("of", "клиент"),
    ("to", "клиент"),
    ("project", "проект"),
];

/// Когда сделана правка, у каждого прогона своё, и сослаться на это нечем.
const CLOCKS: [&str; 1] = ["made_at"];

#[derive(Default)]
pub(super) struct Numbers {
    seen: BTreeMap<&'static str, Vec<Value>>,
}

impl Numbers {
    pub(super) fn translate(&mut self, told: &mut Value) {
        match told {
            Value::Object(fields) => {
                for clock in CLOCKS {
                    fields.remove(clock);
                }
                for (name, value) in fields.iter_mut() {
                    match NUMBERED.iter().find(|(field, _)| field == name) {
                        Some((_, kind)) => self.number(kind, value),
                        None => self.translate(value),
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.translate(item)),
            _ => {}
        }
    }

    /// Номер или список номеров одного рода.
    fn number(&mut self, kind: &'static str, value: &mut Value) {
        if let Value::Array(items) = value {
            return items.iter_mut().for_each(|item| self.number(kind, item));
        }
        if value.is_object() {
            return self.translate(value);
        }
        let seen = self.seen.entry(kind).or_default();
        let found = seen.iter().position(|known| known == value);
        let place = found.unwrap_or_else(|| {
            seen.push(value.clone());
            seen.len() - 1
        });
        *value = json!(format!("{kind} {}", place + 1));
    }
}
