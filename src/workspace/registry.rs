//! Реестр настроек: у каждой имя, место в файле и описание, взятое у самого поля ([`described`](crate::preferences::described)).
//!
//! По нему настройку находят чужие программы, файл настроек узнаёт свои ключи, а нелепые числа встают на край. Своих слов,
//! пределов и исходных значений у реестра нет.
use super::{WindowMemory, WorkspaceSettings};
use crate::preferences::{
    described::{Audience, Described, Field, Limits},
    tree::{at, tree_of},
};
use serde_json::{Value, json};
use std::{fmt, sync::LazyLock};

/// Место в файле: `noise.frames`.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(pub Vec<String>);

impl Key {
    pub fn with(&self, part: &str) -> Self {
        let mut parts = self.0.clone();
        parts.push(part.to_owned());
        Self(parts)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0.join("."))
    }
}

/// Одна настройка. У закрытого раздела она одна на весь раздел: по частям о нём снаружи не говорят.
#[derive(Debug)]
pub struct Setting {
    /// Как её зовут снаружи.
    pub name: String,
    pub key: Key,
    pub field: Field,
}

/// Выбор человека вместе с тем, что закрыто, в порядке файла.
pub fn settings() -> &'static [Setting] {
    static ALL: LazyLock<Vec<Setting>> = LazyLock::new(all_of::<WorkspaceSettings>);
    &ALL
}

/// Память окна.
pub fn memory() -> &'static [Setting] {
    static ALL: LazyLock<Vec<Setting>> = LazyLock::new(all_of::<WindowMemory>);
    &ALL
}

fn all_of<T: Described>() -> Vec<Setting> {
    fn collect(within: &Key, fields: Vec<Field>, all: &mut Vec<Setting>) {
        for mut field in fields {
            let key = within.with(field.name);
            match field.how.inside.take() {
                Some(mut fields) => {
                    // Сказанное о разделе целиком относится к каждой его настройке.
                    if field.how.is_engineering {
                        fields
                            .iter_mut()
                            .for_each(|own| own.how.is_engineering = true);
                    }
                    collect(&key, fields, all);
                }
                None => all.push(Setting {
                    name: field.how.outer_name.map_or(key.to_string(), str::to_owned),
                    key,
                    field,
                }),
            }
        }
    }
    let mut all = Vec::new();
    collect(&Key::default(), T::fields(), &mut all);
    all
}

/// Настройка по имени. Имя внутри закрытого раздела находит сам раздел: `door.web` — это `door`.
pub fn find(name: &str) -> Option<&'static Setting> {
    settings().iter().find(|setting| {
        let inside = name.strip_prefix(&setting.name);
        let is_inside = inside.is_some_and(|rest| rest.starts_with('.'));
        name == setting.name || (setting.is_closed() && is_inside)
    })
}

/// Чем разошлись две записи настроек.
#[cfg(test)]
pub fn changed(before: &WorkspaceSettings, now: &WorkspaceSettings) -> Vec<&'static Setting> {
    let (before, now) = (tree_of(before), tree_of(now));
    let differs = |own: &&Setting| own.value_in(&before) != own.value_in(&now);
    settings().iter().filter(differs).collect()
}

/// Исходные значения деревом.
pub fn usual() -> &'static Value {
    static USUAL: LazyLock<Value> = LazyLock::new(|| tree_of(&WorkspaceSettings::default()));
    &USUAL
}

/// Двух настроек с одним именем не бывает.
impl PartialEq for Setting {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Setting {
    pub fn is_closed(&self) -> bool {
        matches!(self.field.how.audience, Audience::OwnerOnly(_))
    }

    pub fn value_in<'a>(&self, tree: &'a Value) -> &'a Value {
        at(tree, &self.key.0).unwrap_or(&Value::Null)
    }

    pub fn usual(&self) -> &'static Value {
        self.value_in(usual())
    }

    /// Стоит ли в настройках `tree` обычное значение.
    pub fn is_usual_in(&self, tree: &Value) -> bool {
        self.value_in(tree) == self.usual()
    }

    /// Прижимает число к пределам. Остальное возвращает как есть.
    pub fn held(&self, value: Value) -> Value {
        let held = self
            .field
            .how
            .limits
            .zip(value.as_f64())
            .filter(|(limits, number)| !limits.contain(*number))
            .map(|(limits, number)| limits.hold(number));
        match held {
            // Предел целого — тоже целое: дробью он в такое поле не вошёл бы.
            Some(edge) if !value.is_f64() && edge.fract() == 0.0 => (edge as i64).into(),
            Some(edge) => edge.into(),
            None => value,
        }
    }

    /// Каким бывает значение и какое обычное, схемой JSON.
    pub fn schema(&self) -> Value {
        let how = &self.field.how;
        let mut schema = self.field.kind().schema();
        if let Some(words) = &how.words {
            narrow(&mut schema, "string", &|schema| {
                *schema = json!({ "enum": words });
            });
        }
        if let Some(Limits { least, most }) = how.limits {
            let whole = |number: f64| Value::from(number as i64);
            narrow(&mut schema, "integer", &|schema| {
                schema["minimum"] = whole(least);
                schema["maximum"] = whole(most);
            });
            narrow(&mut schema, "number", &|schema| {
                schema["minimum"] = least.into();
                schema["maximum"] = most.into();
            });
        }
        if !self.is_closed() {
            schema["default"] = self.usual().clone();
        }
        schema
    }
}

/// Уточняет ту часть схемы, которая говорит о значениях вида `kind`: у необязательной настройки она лежит глубже.
fn narrow(schema: &mut Value, kind: &str, how: &dyn Fn(&mut Value)) {
    if schema["type"] == kind {
        how(schema);
    } else if let Some(choices) = schema.get_mut("anyOf").and_then(Value::as_array_mut) {
        choices
            .iter_mut()
            .for_each(|choice| narrow(choice, kind, how));
    }
}

#[cfg(test)]
impl Setting {
    /// Другое годное значение той же настройки. `None` — придумать не из чего.
    pub(crate) fn another(&self, now: &Value) -> Option<Value> {
        use crate::preferences::kind::Kind;
        fn of(kind: &Kind, now: &Value) -> Option<Value> {
            match kind {
                Kind::Flag => Some((now != &Value::Bool(true)).into()),
                Kind::Whole { .. } | Kind::Number => {
                    Some(now.as_f64().map_or(7.0.into(), |now| (now + 1.0).into()))
                }
                Kind::Text => Some("other".into()),
                Kind::OneOf(words) => {
                    let plain = words.iter().filter(|(_, carried)| carried.is_none());
                    let mut plain = plain.map(|(word, _)| Value::from(*word));
                    plain.find(|word| word != now)
                }
                Kind::Maybe(of_what) => of(of_what, now),
                _ => None,
            }
        }
        let whole = |value: Value| match value.as_f64() {
            Some(number) if !self.field.accepts(&value) => Value::from(number as i64),
            _ => value,
        };
        let other = self.held(whole(of(&self.field.kind(), now)?));
        // Число стояло на верхнем краю: берут нижний.
        let other = match &self.field.how.limits {
            Some(limits) if other == *now => whole(limits.least.into()),
            _ => other,
        };
        self.field.accepts(&other).then_some(other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Ключи дерева, как их видит файл; закрытый раздел — один ключ.
    fn keys_of(tree: &Value, all: &[Setting], within: &Key, keys: &mut BTreeSet<Key>) {
        for (name, value) in tree.as_object().unwrap() {
            let key = within.with(name);
            if all.iter().any(|setting| setting.key == key) {
                keys.insert(key);
            } else {
                assert!(value.is_object(), "о «{key}» реестр не знает");
                keys_of(value, all, &key, keys);
            }
        }
    }

    /// Поле не добавить молча: без описания раздел не соберётся, а описание, которому в файле ничего не соответствует,
    /// уронит эту проверку.
    #[test]
    fn every_key_of_the_file_is_described_and_every_description_has_a_key() {
        let trees = [
            (settings(), usual().clone()),
            (memory(), tree_of(&WindowMemory::default())),
        ];
        let mut names = BTreeSet::new();
        for (all, tree) in trees {
            let mut keys = BTreeSet::new();
            keys_of(&tree, all, &Key::default(), &mut keys);
            assert_eq!(keys, all.iter().map(|own| own.key.clone()).collect());
            for setting in all {
                assert!(setting.field.told.len() > 10, "{}: нет слов", setting.key);
                assert!(names.insert(setting.key.to_string()), "{}", setting.key);
            }
        }
    }

    /// Что менять можно только с инженерным правом: то, как и сколько программа считает, но не то, что получится в ролике.
    /// Новая настройка сама сюда не попадёт: решает тот, кто её заводит, рядом с полем.
    #[test]
    fn only_the_course_of_computation_asks_for_the_engineering_right() {
        let marked = settings().iter().filter(|own| own.field.how.is_engineering);
        let sections: BTreeSet<_> = marked.map(|own| own.key.0[0].as_str()).collect();
        let expected = [
            "history",
            "object_masks",
            "proxies",
            "render_cache",
            "sound_graphs",
        ];
        assert_eq!(sections, BTreeSet::from(expected));
        let is_marked = |name: &str| find(name).unwrap().field.how.is_engineering;
        // Разделы, отмеченные целиком.
        let whole = ["history.", "proxies.", "render_cache."];
        for own in settings() {
            if whole.iter().any(|section| own.name.starts_with(section)) {
                assert!(is_marked(&own.name), "{}", own.name);
            }
        }
        for name in [
            "sound_graphs.live_block",
            "sound_graphs.file_patience_seconds",
            "object_masks.start_at_once",
            "object_masks.order",
        ] {
            assert!(is_marked(name), "{name}");
        }
        for name in [
            "sound_graphs.quiet_db",
            "sound_graphs.when_late",
            "object_masks.edge_size",
            "noise.frames",
            "smooth_motion.samples",
            "matter.seconds",
        ] {
            assert!(!is_marked(name), "{name}");
        }
    }

    #[test]
    fn the_memory_of_a_window_is_told_to_nobody() {
        let is_window = |own: &Setting| own.field.how.audience == Audience::Window;
        assert!(memory().iter().all(is_window));
        assert!(!settings().iter().any(is_window));
        for own in memory() {
            assert!(find(&own.key.to_string()).is_none(), "{}", own.key);
        }
    }

    /// То, что пускает чужих, пишет на диск, следит или требует предупреждения, перечислено поимённо: сдвинуть границу можно
    /// только осознанной правкой этого списка.
    #[test]
    fn what_is_closed_is_named_here() {
        let closed: Vec<_> = settings().iter().filter(|own| own.is_closed()).collect();
        let closed: Vec<_> = closed.iter().map(|own| own.name.as_str()).collect();
        assert_eq!(
            closed,
            [
                "project.autosave",
                "project.autosave_seconds",
                "speech.model",
                "unsaved_work.safety_copies",
                "unsaved_work.every_seconds",
                "unsaved_work.discarded_days",
                "unsaved_work.overdue_hours",
                "voice.countdown_seconds",
                "tracking.model",
                "tracking.surfaces",
                "object_masks.model",
                "storage.limit_gb",
                "storage.keep_outdated",
                "storage.keep_unused",
                "black_box",
                "clients",
                "door",
                "proxies.options",
            ]
        );
        let places = settings().iter();
        let places = places.filter(|own| matches!(own.field.how.audience, Audience::Place(_)));
        let places: Vec<_> = places.map(|own| own.name.as_str()).collect();
        let known = [
            "templates.folder",
            "storage.folder",
            "proxies.always",
            "proxies.never",
        ];
        assert_eq!(places, known);
        assert_eq!(find("door.web").unwrap().name, "door");
        assert!(find("doorbell").is_none() && find("noise").is_none());
    }

    /// Исходное значение проходит собственные пределы, а число за краем встаёт на край.
    #[test]
    fn usual_values_are_within_their_limits() {
        for setting in settings() {
            let usual = setting.usual().clone();
            assert!(setting.field.accepts(&usual), "{}", setting.name);
            assert_eq!(setting.held(usual.clone()), usual, "{}", setting.name);
            let Some(limits) = setting.field.how.limits else {
                continue;
            };
            assert!(limits.least < limits.most, "{}", setting.name);
            for silly in [u64::MAX.into(), Value::from(i64::MIN)] {
                let held = setting.held(silly);
                assert!(setting.field.accepts(&held), "{}: {held}", setting.name);
            }
        }
    }

    #[test]
    fn a_schema_tells_limits_words_and_the_usual_value() {
        let schema = |name: &str| find(name).unwrap().schema();
        let heavy = schema("proxies.heavy_percent");
        assert_eq!(
            (&heavy["minimum"], &heavy["maximum"]),
            (&json!(5), &json!(100))
        );
        assert_eq!(heavy["default"], 50);
        assert_eq!(schema("motion.seconds")["anyOf"][0]["type"], "number");
        assert!(schema("motion.seconds")["anyOf"][0]["maximum"].is_number());
        let video = schema("render_cache.video");
        assert_eq!(video["anyOf"][0]["enum"][0], "hevc");
        assert_eq!(schema("interface.scale")["enum"][0], "system");
        // Пределы, которые знает только движок.
        assert_eq!(schema("sound_graphs.live_block")["minimum"], 64);
        assert_eq!(schema("sound_graphs.quiet_db")["maximum"], -20.0);
        assert!(schema("project.autosave").get("default").is_none());
    }
}
