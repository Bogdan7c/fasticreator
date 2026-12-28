//! Правка файла настроек по одному ключу: всё, чего перемена не называет, остаётся в тексте как было — чужие ключи, порядок,
//! комментарии.
use super::{
    registry::{Key, Setting},
    store::{FORMAT_VERSION, VERSION, WorkspaceError, leaves_of},
};
use crate::preferences::tree::at;
use serde_json::Value;
use std::collections::BTreeMap;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike};

/// Что стало с одним ключом.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Change {
    /// `null` — значения нет: в файле его не записать, и ключ уходит.
    pub value: Value,
    pub way: Way,
}

/// Как перемену записать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// Человек выбрал своё: ключ стоит в файле.
    Chosen,
    /// Значение исходное. Нового ключа ради него не заводят: сборка с лучшим исходным его бы уже не поменяла. А стоящий ключ
    /// остаётся на месте вместе со словами рядом.
    Usual,
    /// Попросили сбросить: ключ уходит, даже если исходное значение он и держал.
    Forgotten,
}

/// Перемены файла.
pub(super) type Changes = BTreeMap<Key, Change>;

/// Размеры панелей из файла первой версии: выбор человека в них не отличить от исходного.
pub(super) const PIXEL_SIZES: [&str; 3] = ["library_width", "inspector_width", "timeline_height"];

/// С этого начинается новый файл: его открывает человек.
const HEADER: &str = "\
# Настройки Fasticreator: что выбрал человек и каким он оставил окно.
# Файл не входит в проект. Править его можно руками: открытый редактор подхватит правку сам.
# Нет ключа — действует обычное значение.

";

/// Чем настройки `now` отличаются от `before`.
pub(super) fn changes_between(
    all: &[Setting],
    (before, now): (&Value, &Value),
    usual: &Value,
) -> Changes {
    let mut changes = Changes::new();
    for setting in all {
        let [before, now, usual] = [before, now, usual].map(|tree| setting.value_in(tree));
        if before == now {
            continue;
        }
        if setting.is_closed() && now.is_object() {
            // Раздел закрыт целиком, а в файле его ключи лежат порознь: соседние мог поменять и другой.
            let [before, now, usual] =
                [before, now, usual].map(|table| leaves_under(table, &setting.key));
            let keys = before.keys().chain(now.keys());
            for key in keys.filter(|key| before.get(*key) != now.get(*key)) {
                changes.insert(key.clone(), Change::to(now.get(key), usual.get(key)));
            }
        } else {
            let change = Change::to(Some(now), Some(usual));
            changes.insert(setting.key.clone(), change);
        }
    }
    changes
}

impl Change {
    fn to(now: Option<&Value>, usual: Option<&Value>) -> Self {
        let now = now.unwrap_or(&Value::Null);
        Self {
            value: now.clone(),
            way: match now.is_null() || Some(now) == usual {
                true => Way::Usual,
                false => Way::Chosen,
            },
        }
    }

    /// Касается ли перемена того, что лежит в файле сейчас. Сброс убирает только то, что видел сбрасывающий: сменил ключ кто-то ещё —
    /// остаётся чужое, его выбрали позже.
    pub fn is_about(&self, key: &Key, seen: &Value, now: &Value) -> bool {
        self.way != Way::Forgotten || at(seen, &key.0) == at(now, &key.0)
    }

    pub fn forgotten(usual: &Value) -> Self {
        Self {
            value: usual.clone(),
            way: Way::Forgotten,
        }
    }
}

fn leaves_under(table: &Value, key: &Key) -> BTreeMap<Key, Value> {
    let mut leaves = Vec::new();
    leaves_of(table, key, &mut leaves);
    leaves
        .into_iter()
        .filter(|(_, value)| !value.is_null())
        .collect()
}

/// Накладывает перемены на текст.
pub(super) fn patched(text: &str, changes: &Changes) -> Result<String, WorkspaceError> {
    // Разбирали его только что, другим разборщиком того же языка.
    let parsed = |text: &str| {
        text.parse::<DocumentMut>()
            .map_err(|error| WorkspaceError::Malformed {
                line: 1,
                column: 1,
                message: error.message().to_owned(),
            })
    };
    let mut file = parsed(text)?;
    if file.is_empty() {
        // Без единого ключа всё написанное считалось бы концом файла, и новые ключи встали бы над ним.
        let words = if text.trim().is_empty() { HEADER } else { text };
        file = parsed(&format!(
            "{}\n{VERSION} = {FORMAT_VERSION}\n",
            words.trim_end()
        ))?;
    }
    // Слова об ушедших ключах, которым не нашлось соседа.
    let mut orphans = String::new();
    let version = file.get(VERSION).and_then(Item::as_integer);
    if version != Some(FORMAT_VERSION.into()) {
        for name in PIXEL_SIZES {
            remove(file.as_table_mut(), name, &mut orphans);
        }
        set(
            file.as_table_mut(),
            VERSION,
            i64::from(FORMAT_VERSION).into(),
        );
    }
    for (key, Change { value, way }) in changes {
        let Some((name, sections)) = key.0.split_last() else {
            continue;
        };
        let value = written(value).filter(|_| *way != Way::Forgotten);
        match (value, way) {
            (Some(value), Way::Chosen) => {
                let section = section_for_writing(file.as_table_mut(), sections);
                set(section, name, value);
            }
            (value, _) => {
                let Some(section) = section_if_any(file.as_table_mut(), sections) else {
                    continue;
                };
                match value {
                    Some(value) if section.contains_key(name) => set(section, name, value),
                    Some(_) => {}
                    None => remove(section, name, &mut orphans),
                }
            }
        }
    }
    let mut text = file.to_string();
    if !orphans.is_empty() {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&orphans);
    }
    Ok(text)
}

/// Таблица раздела; недостающие заводит. Стояло на её месте что-то другое — это была опечатка, и работать с ней нельзя.
fn section_for_writing<'a>(root: &'a mut Table, sections: &[String]) -> &'a mut dyn TableLike {
    let mut table: &mut dyn TableLike = root;
    for name in sections {
        let place = table.entry(name).or_insert_with(new_section);
        if !place.is_table_like() {
            *place = new_section();
        }
        // Только что поставили именно таблицу.
        let Some(inside) = place.as_table_like_mut() else {
            unreachable!("на месте раздела стоит таблица");
        };
        table = inside;
    }
    table
}

fn new_section() -> Item {
    let mut table = Table::new();
    // Раздел, в котором одни подразделы, своей строки в файле не занимает.
    table.set_implicit(true);
    Item::Table(table)
}

fn section_if_any<'a>(root: &'a mut Table, sections: &[String]) -> Option<&'a mut dyn TableLike> {
    let mut table: &mut dyn TableLike = root;
    for name in sections {
        table = table.get_mut(name)?.as_table_like_mut()?;
    }
    Some(table)
}

/// Меняет значение на месте: комментарий над ключом и за значением остаётся.
fn set(section: &mut dyn TableLike, name: &str, value: toml_edit::Value) {
    match section.get_mut(name) {
        Some(Item::Value(known)) => {
            let decor = known.decor().clone();
            *known = value;
            *known.decor_mut() = decor;
        }
        Some(other) => *other = Item::Value(value),
        None => {
            section.insert(name, Item::Value(value));
        }
    }
}

/// Убирает ключ, но не то, что человек написал о нём: слова переезжают к следующему ключу, а нет его — в конец файла.
fn remove(section: &mut dyn TableLike, name: &str, orphans: &mut String) {
    let words = comments_of(section, name);
    let mut names = section.iter().map(|(name, _)| name.to_owned());
    let next = names.by_ref().skip_while(|own| own != name).nth(1);
    drop(names);
    if section.remove(name).is_none() || words.is_empty() {
        return;
    }
    let next = next.filter(|next| section.get(next).is_some_and(Item::is_value));
    match next.and_then(|next| section.key_mut(&next)) {
        Some(mut key) => {
            let decor = key.leaf_decor_mut();
            let known = decor
                .prefix()
                .and_then(|known| known.as_str())
                .unwrap_or("");
            decor.set_prefix(format!("{words}{}", known.trim_start_matches('\n')));
        }
        None => orphans.push_str(&words),
    }
}

/// Комментарии, стоящие над ключом и за его значением, строками.
fn comments_of(section: &dyn TableLike, name: &str) -> String {
    let above = section.key(name).and_then(|key| key.leaf_decor().prefix());
    let behind = section.get(name).and_then(Item::as_value);
    let behind = behind.and_then(|value| value.decor().suffix());
    let texts = [above, behind].into_iter().flatten();
    let lines = texts.filter_map(|text| text.as_str()).flat_map(str::lines);
    let lines = lines.map(str::trim).filter(|line| line.starts_with('#'));
    lines.map(|line| format!("{line}\n")).collect()
}

/// Значение языком файла. `None` — отсутствующее: в TOML его не пишут.
fn written(value: &Value) -> Option<toml_edit::Value> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(flag) => (*flag).into(),
        Value::Number(number) => match number.as_i64() {
            Some(whole) => whole.into(),
            None => number.as_f64()?.into(),
        },
        Value::String(text) => text.as_str().into(),
        Value::Array(list) => list.iter().filter_map(written).collect::<Array>().into(),
        Value::Object(fields) => {
            let fields = fields.iter();
            let fields = fields.filter_map(|(name, value)| Some((name, written(value)?)));
            fields.collect::<InlineTable>().into()
        }
    })
}
