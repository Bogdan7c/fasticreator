//! Схемы как данные: ссылки на типы, сверка значения со схемой и обход значения вместе с ней.
//!
//! Сверка нужна не для разбора — его делают сами типы, — а чтобы по пометкам схемы найти в значении имена объектов,
//! моменты, тексты и пути. Поэтому она знает только то, что пишет в схемы сам этот крейт; что это всё, следит тест.
use crate::wire::ids::KEY_PATTERN;
use property::Id;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

/// Так именованные типы зовутся в самостоятельной схеме.
pub(crate) const OWN_TYPES: &str = "#/$defs/";

/// Слова схемы, которые понимает сверка. Остальные на то, подходит ли значение, не влияют.
pub const UNDERSTOOD: &[&str] = &[
    "$ref",
    "additionalProperties",
    "allOf",
    "anyOf",
    "const",
    "enum",
    "items",
    "maxItems",
    "maxLength",
    "maximum",
    "minItems",
    "minLength",
    "minimum",
    "oneOf",
    "patternProperties",
    "prefixItems",
    "properties",
    "required",
    "type",
];

/// Слова JSON Schema, которые только рассказывают о значении. Собственные пометки языка перечислены в
/// [`MARKS`](super::marks::MARKS).
pub const DESCRIPTIVE: &[&str] = &[
    "contentEncoding",
    "default",
    "description",
    "examples",
    "format",
    "pattern",
    "title",
];

/// Именованные типы одного направления: входа или ответа.
#[derive(Clone, Debug, Default)]
pub(crate) struct Types(pub(crate) Map<String, Value>);

impl Types {
    fn target(&self, schema: &Value) -> Option<&Value> {
        let name = schema.get("$ref")?.as_str()?.strip_prefix(OWN_TYPES)?;
        self.0.get(name)
    }

    /// Подходит ли значение под схему.
    pub(crate) fn fits(&self, schema: &Value, value: &Value) -> bool {
        let rules = match schema {
            Value::Bool(anything) => return *anything,
            Value::Object(rules) => rules,
            _ => return false,
        };
        rules.iter().all(|(word, rule)| match word.as_str() {
            "$ref" => self
                .target(schema)
                .is_some_and(|target| self.fits(target, value)),
            "type" => is_of_type(rule, value),
            "const" => rule == value,
            "enum" => each(rule).any(|allowed| allowed == value),
            "allOf" => each(rule).all(|part| self.fits(part, value)),
            "anyOf" => each(rule).any(|part| self.fits(part, value)),
            "oneOf" => each(rule).filter(|part| self.fits(part, value)).count() == 1,
            "minimum" => {
                number(value).is_none_or(|own| number(rule).is_some_and(|edge| own >= edge))
            }
            "maximum" => {
                number(value).is_none_or(|own| number(rule).is_some_and(|edge| own <= edge))
            }
            "minLength" => size(
                value.as_str().map(|text| text.chars().count()),
                rule,
                usize::ge,
            ),
            "maxLength" => size(
                value.as_str().map(|text| text.chars().count()),
                rule,
                usize::le,
            ),
            "minItems" => size(value.as_array().map(Vec::len), rule, usize::ge),
            "maxItems" => size(value.as_array().map(Vec::len), rule, usize::le),
            "required" => value.as_object().is_none_or(|fields| {
                each(rule).all(|name| name.as_str().is_some_and(|name| fields.contains_key(name)))
            }),
            "properties" => value.as_object().is_none_or(|fields| {
                let mut fields = fields.iter();
                fields.all(|(name, field)| {
                    rule.get(name).is_none_or(|schema| self.fits(schema, field))
                })
            }),
            "patternProperties" | "additionalProperties" => {
                value.as_object().is_none_or(|fields| {
                    let mut extra = fields.iter();
                    extra.all(|(name, field)| {
                        let schema = schema_of_extra(rules, name);
                        schema.is_none_or(|schema| self.fits(schema, field))
                    })
                })
            }
            "prefixItems" => value.as_array().is_none_or(|items| {
                each(rule)
                    .zip(items)
                    .all(|(schema, item)| self.fits(schema, item))
            }),
            "items" => value.as_array().is_none_or(|items| {
                let first = rules.get("prefixItems").map_or(0, |own| each(own).count());
                items.iter().skip(first).all(|item| self.fits(rule, item))
            }),
            _ => true,
        })
    }

    /// Проходит значение вместе со схемой, от наружного к внутреннему. Посетитель видит пометки каждого уровня и может
    /// значение заменить; куда он велел не заходить, туда обход не идёт.
    pub(crate) fn walk(
        &self,
        schema: &Value,
        value: &mut Value,
        visit: &mut dyn FnMut(&Map<String, Value>, &mut Value) -> Step,
    ) -> Step {
        let Value::Object(rules) = schema else {
            return Step::Inside;
        };
        if visit(rules, value) == Step::Past {
            return Step::Past;
        }
        if let Some(target) = self.target(schema)
            && self.walk(target, value, visit) == Step::Past
        {
            return Step::Past;
        }
        for word in ["allOf", "anyOf", "oneOf"] {
            let parts = rules.get(word).into_iter().flat_map(each);
            for part in parts {
                if self.fits(part, value) && self.walk(part, value, visit) == Step::Past {
                    return Step::Past;
                }
            }
        }
        match value {
            Value::Object(fields) => {
                let known = rules.get("properties");
                for (name, field) in fields {
                    let own = known.and_then(|known| known.get(name));
                    if let Some(schema) = own.or_else(|| schema_of_extra(rules, name)) {
                        self.walk(schema, field, visit);
                    }
                }
            }
            Value::Array(items) => {
                let first: Vec<_> = rules
                    .get("prefixItems")
                    .into_iter()
                    .flat_map(each)
                    .collect();
                let rest = rules.get("items");
                for (index, item) in items.iter_mut().enumerate() {
                    if let Some(schema) = first.get(index).copied().or(rest) {
                        self.walk(schema, item, visit);
                    }
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
        Step::Inside
    }

    /// Та же схема, которой больше ничего снаружи не нужно: типы, на которые она ссылается, лежат внутри неё.
    pub(crate) fn standalone(&self, schema: &Value) -> Value {
        let mut used = BTreeSet::new();
        self.gather(schema, &mut used);
        let mut whole = schema.clone();
        if let Value::Object(fields) = &mut whole
            && !used.is_empty()
        {
            let own = used.into_iter();
            let own = own.filter_map(|name| Some((name.clone(), self.0.get(&name)?.clone())));
            fields.insert("$defs".to_owned(), Value::Object(own.collect()));
        }
        whole
    }

    /// Дописывает умолчания, которые генератор схем не назвал: пустое он опускает так же, как опускает его запись. Пустое
    /// видно по самой схеме: `null` там, где он допустим, пустой список, запись без единого поля. Непустые умолчания
    /// поля называют сами, см. [`always_named`](crate::wire::always_named).
    pub(crate) fn name_defaults(&self, schema: &mut Value) {
        match schema {
            Value::Object(rules) => {
                let required = rules.get("required").cloned().unwrap_or_default();
                if let Some(Value::Object(fields)) = rules.get_mut("properties") {
                    let optional = fields
                        .iter_mut()
                        .filter(|(name, _)| !each(&required).any(|own| own == name.as_str()));
                    for (_, field) in optional {
                        let empty = [Value::Null, json!([]), json!({})];
                        let mut empty = empty.into_iter();
                        let empty = empty.find(|empty| self.fits(field, empty));
                        if let Some((rules, empty)) = field.as_object_mut().zip(empty) {
                            rules.entry("default").or_insert(empty);
                        }
                    }
                }
                for (word, rule) in rules {
                    match rule {
                        // Здесь лежат не слова схемы, а имена полей: среди них бывает и «properties».
                        Value::Object(fields) if word == "properties" => {
                            let schemas = fields.values_mut();
                            schemas.for_each(|schema| self.name_defaults(schema));
                        }
                        _ if word != "default" => self.name_defaults(rule),
                        _ => {}
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.name_defaults(item)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }

    /// Обходит саму схему вместе с типами, на которые она ссылается. Каждый тип — один раз.
    pub(crate) fn gather_marks(&self, schema: &Value, visit: &mut dyn FnMut(&Map<String, Value>)) {
        let mut used = BTreeSet::new();
        self.gather(schema, &mut used);
        let own = used.iter().filter_map(|name| self.0.get(name));
        for schema in std::iter::once(schema).chain(own) {
            each_rules(schema, visit);
        }
    }

    fn gather(&self, schema: &Value, used: &mut BTreeSet<String>) {
        match schema {
            Value::Object(fields) => {
                let name = schema.get("$ref").and_then(Value::as_str);
                let name = name.and_then(|name| name.strip_prefix(OWN_TYPES));
                if let Some((name, target)) = name.zip(self.target(schema))
                    && used.insert(name.to_owned())
                {
                    self.gather(target, used);
                }
                fields.values().for_each(|field| self.gather(field, used));
            }
            Value::Array(items) => items.iter().for_each(|item| self.gather(item, used)),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
}

/// Идти ли обходу внутрь того, на чём он стоит.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Inside,
    Past,
}

fn each_rules(schema: &Value, visit: &mut dyn FnMut(&Map<String, Value>)) {
    match schema {
        Value::Object(rules) => {
            visit(rules);
            rules.values().for_each(|rule| each_rules(rule, visit));
        }
        Value::Array(items) => items.iter().for_each(|item| each_rules(item, visit)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Стирает пометку везде, где она стоит.
pub(crate) fn forget(schema: &mut Value, mark: &str) {
    match schema {
        Value::Object(rules) => {
            rules.remove(mark);
            rules.values_mut().for_each(|rule| forget(rule, mark));
        }
        Value::Array(items) => items.iter_mut().for_each(|item| forget(item, mark)),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// Те же схемы, но типы лежат по другому адресу.
pub(crate) fn repointed(schema: &Value, types: &str) -> Value {
    match schema {
        Value::Object(fields) => {
            let fields = fields.iter().map(|(name, field)| {
                let field = match field.as_str().and_then(|link| link.strip_prefix(OWN_TYPES)) {
                    Some(target) if name == "$ref" => Value::String(format!("{types}{target}")),
                    _ => repointed(field, types),
                };
                (name.clone(), field)
            });
            Value::Object(fields.collect())
        }
        Value::Array(items) => items.iter().map(|item| repointed(item, types)).collect(),
        plain => plain.clone(),
    }
}

/// Схема поля, которого нет среди названных. Таблицы с именами-ключами схема описывает образцом имени: образец в языке
/// один, см. [`KEY_PATTERN`].
fn schema_of_extra<'a>(rules: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    let named = rules.get("properties").and_then(|known| known.get(name));
    if named.is_some() {
        return None;
    }
    let patterned = rules.get("patternProperties");
    let patterned = patterned.and_then(|patterns| patterns.get(KEY_PATTERN));
    let patterned = patterned.filter(|_| Id::new(name).is_some());
    patterned.or_else(|| rules.get("additionalProperties"))
}

fn each(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64()
}

fn size(own: Option<usize>, edge: &Value, fits: fn(&usize, &usize) -> bool) -> bool {
    let edge = edge.as_u64().and_then(|edge| usize::try_from(edge).ok());
    own.zip(edge).is_none_or(|(own, edge)| fits(&own, &edge))
}

fn is_of_type(rule: &Value, value: &Value) -> bool {
    let is = |word: &Value| match (word.as_str(), value) {
        (Some("null"), Value::Null)
        | (Some("boolean"), Value::Bool(_))
        | (Some("number"), Value::Number(_))
        | (Some("string"), Value::String(_))
        | (Some("array"), Value::Array(_))
        | (Some("object"), Value::Object(_)) => true,
        (Some("integer"), Value::Number(own)) => {
            own.is_i64() || own.is_u64() || own.as_f64().is_some_and(|own| own.fract() == 0.0)
        }
        _ => false,
    };
    match rule {
        Value::Array(words) => words.iter().any(is),
        word => is(word),
    }
}
