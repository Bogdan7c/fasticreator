//! Чем один документ отличается от другого, по одному полю.
//!
//! Нужно это двум вопросам проверок служб: что из лежавшего в документе переписал её итог и цело ли решённое рукой. Списка полей и здесь нет: сравнивают две записи файла.
//!
//! Предметы с номерами (дорожки, клипы, эффекты) узнают по номеру, а не по месту в списке: от соседней вставки место сдвигается, а предмет остаётся прежним.
use super::{encoded, put, read};
use crate::model::project::Project;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Счётчик номеров растёт от всякой добавки. Решением он не бывает, и сравнивать его незачем.
const COUNTER: &str = "next_number";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// Поле было у предмета и раньше, хотя бы и пустым, а стало другим.
    Rewritten,
    /// В списке прибавился предмет, которого не было.
    Added,
    /// Предмет из списка пропал.
    Gone,
}

/// Одно различие.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// Где: `tracks/#3/clips/#7/follow`. Решётка — номер предмета.
    pub field: String,
    pub how: How,
    /// Каким стало. Пусто — стало тем, что стоит по умолчанию, или пропало.
    pub now: Value,
    /// То же место в записи первого документа. У прибавившегося и пропавшего это весь список.
    place: String,
}

/// Чем `after` отличается от `before`.
pub fn changed(before: &Project, after: &Project) -> Result<Vec<Changed>, String> {
    let (before, after) = (encoded(before)?, encoded(after)?);
    let mut found = Vec::new();
    let root = Spot {
        place: "/project".to_owned(),
        field: String::new(),
    };
    compare(&root, &before["project"], &after["project"], &mut found);
    Ok(found)
}

impl Changed {
    /// Документ `before`, в котором сменилось только это. Ошибка — отдельно от остального такое поле не читается.
    pub fn alone_in(&self, before: &Project) -> Result<Project, String> {
        let mut record = encoded(before)?;
        let now = self.now.clone();
        put(&mut record, &self.place, now).ok_or_else(|| format!("нет места {}", self.field))?;
        read(&record)
    }
}

/// Где мы в записи: словами для человека и указателем в первом документе.
struct Spot {
    place: String,
    field: String,
}

impl Spot {
    fn inside(&self, name: &str, called: &str) -> Self {
        let field = match self.field.as_str() {
            "" => called.to_owned(),
            field => format!("{field}/{called}"),
        };
        Self {
            place: format!("{}/{name}", self.place),
            field,
        }
    }

    fn says(&self, how: How, now: &Value) -> Changed {
        Changed {
            field: self.field.clone(),
            how,
            now: now.clone(),
            place: self.place.clone(),
        }
    }
}

fn compare(spot: &Spot, before: &Value, after: &Value, found: &mut Vec<Changed>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(before), Value::Object(after)) => {
            compare_fields(spot, before, after, found);
        }
        (Value::Array(one), Value::Array(other)) => {
            match (numbered(one), numbered(other)) {
                (Some(one), Some(other)) => compare_items(spot, &one, &other, after, found),
                // Список значений — одно значение.
                _ => found.push(spot.says(How::Rewritten, after)),
            }
        }
        _ => found.push(spot.says(How::Rewritten, after)),
    }
}

fn compare_fields(
    spot: &Spot,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
    found: &mut Vec<Changed>,
) {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    for name in names.into_iter().filter(|name| *name != COUNTER) {
        let of = |fields: &Map<String, Value>| fields.get(name).cloned().unwrap_or_default();
        let (before, after) = (of(before), of(after));
        let inner = spot.inside(name, name);
        // Пустой список файл не пишет вовсе, а прибавилось в нём так же, как в полном.
        let is_list = |own: &Value| own.is_array();
        let filled = |own: Value, other: &Value| match own {
            Value::Null if is_list(other) => Value::Array(Vec::new()),
            own => own,
        };
        let (one, other) = (filled(before.clone(), &after), filled(after, &before));
        compare(&inner, &one, &other, found);
    }
}

/// Предметы с их номерами. `None` — в списке лежат не они.
fn numbered(items: &[Value]) -> Option<Vec<(String, usize, &Value)>> {
    let items = items.iter().enumerate();
    let known = items.map(|(at, item)| {
        let id = item.get("id")?;
        let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        Some((id, at, item))
    });
    known.collect()
}

fn compare_items(
    spot: &Spot,
    before: &[(String, usize, &Value)],
    after: &[(String, usize, &Value)],
    list: &Value,
    found: &mut Vec<Changed>,
) {
    for (id, at, item) in before {
        match after.iter().find(|(own, ..)| own == id) {
            Some((_, _, now)) => {
                let inner = spot.inside(&at.to_string(), &format!("#{id}"));
                compare(&inner, item, now, found);
            }
            None => found.push(whole(spot, id, How::Gone, list)),
        }
    }
    let is_new = |id: &String| !before.iter().any(|(own, ..)| own == id);
    let added = after.iter().filter(|(id, ..)| is_new(id));
    found.extend(added.map(|(id, ..)| whole(spot, id, How::Added, list)));
}

/// Предмет прибавился или пропал: сменился весь список.
fn whole(spot: &Spot, id: &str, how: How, list: &Value) -> Changed {
    let named = spot.inside("", &format!("#{id}"));
    Changed {
        field: named.field,
        how,
        now: list.clone(),
        place: spot.place.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::{How, changed};
    use crate::{
        editor::{EditorCommand, Rehearsal},
        model::{
            knowledge::Knowledge,
            project::{LinkPolicy, Place},
            time::Time,
            tracking::scene::Scene,
        },
    };

    #[test]
    fn each_field_is_named_once_and_read_alone() {
        let scene = Scene::new();
        let before = scene.project.clone();
        let known = Knowledge::default();
        let after = |command| {
            let done = Rehearsal::of(&before, Place::MAIN, [command], &known);
            done.into_document()
        };
        assert!(changed(&before, &before).unwrap().is_empty());

        let hidden = after(EditorCommand::SetClipsEnabled {
            clips: vec![scene.title],
            enabled: false,
            links: LinkPolicy::IgnoreLinks,
        });
        let found = changed(&before, &hidden).unwrap();
        let [one] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(one.how, How::Rewritten);
        let clip = format!("clips/#{}/", scene.title.value());
        assert!(one.field.contains(&clip), "{}", one.field);
        let alone = one.alone_in(&before).unwrap();
        assert!(changed(&alone, &hidden).unwrap().is_empty());

        let marked = after(EditorCommand::AddMarker { at: Time::ZERO });
        let found = changed(&before, &marked).unwrap();
        assert!(
            matches!(&found[..], [one] if one.how == How::Added),
            "{found:?}"
        );
        let found = changed(&marked, &before).unwrap();
        assert!(
            matches!(&found[..], [one] if one.how == How::Gone),
            "{found:?}"
        );
    }
}
