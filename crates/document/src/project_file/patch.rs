//! Отличия одной записи от другой: ветка лежит в файле не вторым проектом, а тем, чем она отличается.
//!
//! Списки объектов сверяют по их номерам, поэтому убранный клип не переписывает всех, кто стоял за ним. Остальное сличают по
//! местам: словарь — по именам полей, а список без номеров меняют целиком. Знать, что в записи написано, для этого не нужно:
//! новое поле проекта само попадает и в ветки.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};

/// Имя поля, по которому узнают запись списка.
const NUMBER: &str = "id";

/// Одно отличие. `at` — путь от корня: имя поля в словаре и номер записи в списке.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangeFile {
    pub at: Vec<Value>,
    #[serde(flatten)]
    pub change: Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Changed {
    /// Здесь теперь это. Новая запись встаёт в конец своего списка.
    Put(Value),
    /// Здесь теперь ничего. Значение всегда `true`: по-другому запись без него не прочлась бы.
    Drop(bool),
    /// Записи списка стоят в этом порядке.
    Order(Vec<Value>),
}

/// Отличия не ложатся на эту запись: файл правили не этой программой, или он испорчен.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unfitting;

/// Чем `now` отличается от `was`.
pub fn changes_between(was: &Value, now: &Value) -> Vec<ChangeFile> {
    let mut found = Found::default();
    found.compare(was, now);
    found.changes
}

#[derive(Default)]
struct Found {
    path: Vec<Value>,
    changes: Vec<ChangeFile>,
}

impl Found {
    fn note(&mut self, change: Changed) {
        self.changes.push(ChangeFile {
            at: self.path.clone(),
            change,
        });
    }

    fn inside(&mut self, step: Value, compare: impl FnOnce(&mut Self)) {
        self.path.push(step);
        compare(self);
        self.path.pop();
    }

    fn compare(&mut self, was: &Value, now: &Value) {
        if was == now {
            return;
        }
        match (was, now) {
            (Value::Object(was), Value::Object(now)) => self.compare_fields(was, now),
            (Value::Array(was_list), Value::Array(now_list)) => {
                match (by_number(was_list), by_number(now_list)) {
                    (Some(was), Some(now)) => {
                        self.compare_lists((was_list, &was), (now_list, &now));
                    }
                    _ => self.note(Changed::Put(now.clone())),
                }
            }
            _ => self.note(Changed::Put(now.clone())),
        }
    }

    fn compare_fields(&mut self, was: &Map<String, Value>, now: &Map<String, Value>) {
        for name in was.keys().filter(|name| !now.contains_key(*name)) {
            self.inside(Value::from(name.as_str()), |found| {
                found.note(Changed::Drop(true));
            });
        }
        for (name, value) in now {
            self.inside(Value::from(name.as_str()), |found| match was.get(name) {
                Some(was) => found.compare(was, value),
                None => found.note(Changed::Put(value.clone())),
            });
        }
    }

    fn compare_lists(
        &mut self,
        (was, was_known): (&[Value], &BTreeMap<String, &Value>),
        (now, now_known): (&[Value], &BTreeMap<String, &Value>),
    ) {
        let gone = |item: &&Value| !now_known.contains_key(&name_of(item));
        for item in was.iter().filter(gone) {
            self.inside(item[NUMBER].clone(), |found| {
                found.note(Changed::Drop(true));
            });
        }
        for item in now {
            let known = was_known.get(&name_of(item));
            self.inside(item[NUMBER].clone(), |found| match known {
                Some(was) => found.compare(was, item),
                None => found.note(Changed::Put(item.clone())),
            });
        }
        // Таким список выйдет сам: оставшиеся на своих местах, новые — в конце.
        let kept = was.iter().filter(|item| !gone(item));
        let fresh = now
            .iter()
            .filter(|item| !was_known.contains_key(&name_of(item)));
        let own = kept.chain(fresh).map(|item| &item[NUMBER]);
        if !own.eq(now.iter().map(|item| &item[NUMBER])) {
            let order = now.iter().map(|item| item[NUMBER].clone());
            self.note(Changed::Order(order.collect()));
        }
    }
}

/// Номер записи ключом: у видов графики и таблиц цвета это слова, у остальных — числа.
fn name_of(item: &Value) -> String {
    item[NUMBER].to_string()
}

/// Записи списка по номерам. `None` — это список не объектов, или номера в нём повторяются.
fn by_number(list: &[Value]) -> Option<BTreeMap<String, &Value>> {
    let mut known = BTreeMap::new();
    for item in list {
        let number = item.get(NUMBER)?;
        if !(number.is_u64() || number.is_string()) || known.insert(name_of(item), item).is_some() {
            return None;
        }
    }
    Some(known)
}

/// Делает из `was` запись, от которой отсчитали `changes`.
pub fn change(mut was: Value, changes: &[ChangeFile]) -> Result<Value, Unfitting> {
    for one in changes {
        apply(&mut was, one)?;
    }
    Ok(was)
}

fn apply(root: &mut Value, one: &ChangeFile) -> Result<(), Unfitting> {
    let Some((last, path)) = one.at.split_last() else {
        // Меняют саму запись целиком.
        return match &one.change {
            Changed::Put(value) => {
                root.clone_from(value);
                Ok(())
            }
            Changed::Order(order) => reorder(root, order),
            Changed::Drop(_) => Err(Unfitting),
        };
    };
    let mut place = root;
    for step in path {
        place = step_into(place, step).ok_or(Unfitting)?;
    }
    match &one.change {
        Changed::Order(order) => reorder(step_into(place, last).ok_or(Unfitting)?, order),
        Changed::Put(value) => put(place, last, value.clone()),
        Changed::Drop(_) => drop_at(place, last),
    }
}

fn step_into<'a>(place: &'a mut Value, step: &Value) -> Option<&'a mut Value> {
    match place {
        Value::Object(fields) => fields.get_mut(step.as_str()?),
        Value::Array(list) => list.iter_mut().find(|item| item.get(NUMBER) == Some(step)),
        _ => None,
    }
}

fn put(place: &mut Value, step: &Value, value: Value) -> Result<(), Unfitting> {
    match place {
        Value::Object(fields) => {
            let name = step.as_str().ok_or(Unfitting)?;
            fields.insert(name.to_owned(), value);
        }
        Value::Array(list) => {
            if value.get(NUMBER) != Some(step) {
                return Err(Unfitting);
            }
            match list.iter_mut().find(|item| item.get(NUMBER) == Some(step)) {
                Some(known) => *known = value,
                None => list.push(value),
            }
        }
        _ => return Err(Unfitting),
    }
    Ok(())
}

fn drop_at(place: &mut Value, step: &Value) -> Result<(), Unfitting> {
    let is_dropped = match place {
        Value::Object(fields) => {
            let name = step.as_str().ok_or(Unfitting)?;
            fields.remove(name).is_some()
        }
        Value::Array(list) => {
            let before = list.len();
            list.retain(|item| item.get(NUMBER) != Some(step));
            list.len() < before
        }
        _ => false,
    };
    is_dropped.then_some(()).ok_or(Unfitting)
}

fn reorder(place: &mut Value, order: &[Value]) -> Result<(), Unfitting> {
    let Value::Array(list) = place else {
        return Err(Unfitting);
    };
    let distinct: HashSet<String> = order.iter().map(Value::to_string).collect();
    if order.len() != list.len() || distinct.len() != order.len() {
        return Err(Unfitting);
    }
    let mut known: BTreeMap<String, Value> = std::mem::take(list)
        .into_iter()
        .map(|item| (name_of(&item), item))
        .collect();
    let ordered = order.iter().map(|number| known.remove(&number.to_string()));
    *list = ordered.collect::<Option<_>>().ok_or(Unfitting)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Отличия возвращают запись в точности, и сами переживают дорогу через текст.
    fn both_ways(was: &Value, now: &Value) -> usize {
        let mut most = 0;
        for (was, now) in [(was, now), (now, was)] {
            let changes = changes_between(was, now);
            let text = serde_json::to_string(&changes).unwrap();
            let read: Vec<ChangeFile> = serde_json::from_str(&text).unwrap();
            assert_eq!(read, changes);
            assert_eq!(change(was.clone(), &read).as_ref(), Ok(now), "{text}");
            most = most.max(changes.len());
        }
        most
    }

    #[test]
    fn only_what_differs_is_written() {
        let was = json!({ "tracks": [
            { "id": 1, "clips": [{ "id": 5, "x": 1.5 }, { "id": 6 }, { "id": 7 }] },
            { "id": 2, "clips": [] },
        ], "size": [1, 2], "name": "A" });
        let mut now = was.clone();
        now["tracks"][0]["clips"][0]["x"] = json!(2.5);
        assert_eq!(both_ways(&was, &now), 1);
        // Убрали первый: остальные не названы.
        now["tracks"][0]["clips"].as_array_mut().unwrap().remove(0);
        assert_eq!(changes_between(&was, &now).len(), 1);
        both_ways(&was, &now);
        now["tracks"].as_array_mut().unwrap().swap(0, 1);
        now["size"] = json!([2]);
        now["tracks"][0]["note"] = json!(null);
        both_ways(&was, &now);
        both_ways(
            &json!({ "a": [{ "id": "x" }] }),
            &json!({ "a": [{ "id": "y" }, { "id": "x" }] }),
        );
        // Номера повторяются или их нет вовсе: список меняют целиком.
        both_ways(&json!([{ "id": 1 }, { "id": 1 }]), &json!([{ "id": 1 }]));
        both_ways(&json!({ "a": 1 }), &json!([1]));
        assert_eq!(changes_between(&was, &was), []);
    }

    #[test]
    fn a_stranger_is_refused() {
        let was = json!({ "tracks": [{ "id": 1 }], "name": "A" });
        let of = |at: Value, change| ChangeFile {
            at: at.as_array().unwrap().clone(),
            change,
        };
        for wrong in [
            of(json!(["tracks", 9, "x"]), Changed::Put(json!(1))),
            of(json!(["tracks", 9]), Changed::Drop(true)),
            of(json!(["tracks", 9]), Changed::Put(json!({ "id": 8 }))),
            of(json!(["tracks"]), Changed::Order(vec![json!(2)])),
            of(json!(["tracks"]), Changed::Order(vec![json!(1), json!(1)])),
            of(json!(["name"]), Changed::Order(Vec::new())),
            of(json!(["name", "x"]), Changed::Put(json!(1))),
            of(json!([3]), Changed::Put(json!(1))),
            of(json!([]), Changed::Drop(true)),
        ] {
            assert_eq!(
                change(was.clone(), std::slice::from_ref(&wrong)),
                Err(Unfitting),
                "{wrong:?}"
            );
        }
    }
}
