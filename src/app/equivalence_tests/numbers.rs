//! Номера, которые у каждого прогона свои: версии, операции, клиенты, личность проекта. Их не выбрасывают, а переводят в
//! слова о том, чьи они на самом деле: чья просьба, кто просил, насколько ушла версия. Чужой номер на месте своего виден,
//! даже когда он в новости один.
use protocol::{ClientId, Revision};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Имя поля и то, чьи в нём номера.
const NUMBERED: [(&str, &str); 14] = [
    ("revision", VERSION),
    ("operation", OPERATION),
    ("undone", OPERATION),
    ("waited", OPERATION),
    ("repeats", OPERATION),
    ("client", CLIENT),
    ("of", CLIENT),
    ("to", CLIENT),
    ("project", "проект"),
    ("job", JOB),
    ("jobs", JOB),
    ("edit", VERSION),
    ("at", VERSION),
    ("event", "событие"),
];
/// Этими же именами зовут и другое: момент монтажа, вид новости. Номер там только число.
const NUMBER_ONLY: [&str; 2] = ["at", "event"];
/// А этим — и повтор узора в музыке. Номер там только ключ своей же просьбы.
const OWN_KEY_ONLY: [&str; 1] = ["repeats"];
const JOB: &str = "работа";
const VERSION: &str = "версия";
const OPERATION: &str = "операция";
const CLIENT: &str = "клиент";

/// Когда сделана правка, у каждого прогона своё, и сослаться на это нечем.
const CLOCKS: [&str; 1] = ["made_at"];

/// Кто на самом деле просил и с какой версии начал.
#[derive(Clone, Debug)]
pub(super) struct Senders {
    pub(super) actor: ClientId,
    pub(super) watcher: ClientId,
    pub(super) requests: Requests,
    /// Подтверждённая версия главной ветки перед намерением.
    pub(super) base: Revision,
}

/// По чему узнают имя операции исполнителя.
#[derive(Clone, Debug)]
pub(super) struct Requests {
    /// С этого начинаются имена, которые исполнитель даёт сам или получает от ядра.
    pub(super) prefixes: Vec<String>,
    /// Номер последней просьбы до намерения: тот, кто считает их подряд, старшие выдать ещё не мог.
    pub(super) after: Option<u64>,
}

impl Requests {
    fn are_own(&self, operation: &str) -> bool {
        let mut rests = self
            .prefixes
            .iter()
            .filter_map(|prefix| operation.strip_prefix(prefix.as_str()));
        let Some(rest) = rests.next() else {
            return false;
        };
        let is_later = |after| rest.parse::<u64>().is_ok_and(|number| number > after);
        self.after.is_none_or(is_later)
    }
}

pub(super) struct Numbers {
    senders: Senders,
    seen: BTreeMap<String, Vec<Value>>,
}

impl Numbers {
    pub(super) fn of(senders: Senders) -> Self {
        Self {
            senders,
            seen: BTreeMap::new(),
        }
    }

    pub(super) fn translate(&mut self, told: &mut Value) {
        match told {
            Value::Object(fields) => {
                for clock in CLOCKS {
                    fields.remove(clock);
                }
                for (name, value) in fields.iter_mut() {
                    let is_number = match name.as_str() {
                        own if NUMBER_ONLY.contains(&own) => value.is_u64(),
                        own if OWN_KEY_ONLY.contains(&own) => value
                            .as_str()
                            .is_some_and(|key| self.senders.requests.are_own(key)),
                        _ => true,
                    };
                    let known = NUMBERED.iter().filter(|_| is_number);
                    match known.into_iter().find(|(field, _)| field == name) {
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
        let senders = &self.senders;
        let named = match kind {
            VERSION => {
                let base = senders.base.0;
                value.as_u64().map(|own| match own.checked_sub(base) {
                    Some(passed) => format!("{kind} +{passed}"),
                    None => format!("{kind} -{}", base - own),
                })
            }
            CLIENT if value.as_u64() == Some(senders.actor.0) => {
                Some(format!("{kind}: исполнитель"))
            }
            CLIENT if value.as_u64() == Some(senders.watcher.0) => {
                Some(format!("{kind}: наблюдатель"))
            }
            _ => None,
        };
        let named = named.unwrap_or_else(|| {
            // Остальное нумеруют по первому появлению, чужое отдельно от своего.
            let is_own_operation = kind == OPERATION
                && value
                    .as_str()
                    .is_some_and(|own| senders.requests.are_own(own));
            let whose = match kind {
                OPERATION if is_own_operation => kind.to_owned(),
                OPERATION | CLIENT => format!("чужое: {kind}"),
                _ => kind.to_owned(),
            };
            let seen = self.seen.entry(whose.clone()).or_default();
            let found = seen.iter().position(|known| known == value);
            let place = found.unwrap_or_else(|| {
                seen.push(value.clone());
                seen.len() - 1
            });
            format!("{whose} {}", place + 1)
        });
        *value = json!(named);
    }
}
