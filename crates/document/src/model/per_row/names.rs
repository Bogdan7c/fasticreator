//! Имена файлов по образцу: «{City}-story» даёт «Kyiv-story», «Odesa-story»…
use super::Field;
use crate::model::{outside::OutsideValue, table::Table};
use std::collections::HashSet;

/// Номер строки в образце.
const NUMBER: &str = "#";
/// Длиннее имён часть файловых систем не берёт, а рядом нужно место для формата кадра и расширения.
const MOST_LETTERS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameTemplate(String);

/// Образец для новой таблицы: колонка, которая пишет первый текст графики, иначе самая первая.
pub fn usual_template(fields: &[Field], table: &Table) -> String {
    let words = fields.iter().find_map(|field| match field.knob.home {
        OutsideValue::Words(_) => field.column,
        _ => None,
    });
    let column = table.sheet().columns().get(words.unwrap_or(0));
    column.map_or_else(|| format!("{{{NUMBER}}}"), |name| format!("{{{name}}}"))
}

impl NameTemplate {
    pub fn new(text: &str) -> Self {
        Self(text.to_owned())
    }

    /// Имена строк `rows` без расширения. Все разные: файлы не должны затереть друг друга.
    pub fn names(&self, table: &Table, rows: impl Iterator<Item = usize>) -> Vec<String> {
        let mut taken = HashSet::new();
        rows.map(|row| {
            let name = self.name(table, row);
            let numbered = (2..).map(|number| format!("{name} {number}"));
            let free = std::iter::once(name.clone()).chain(numbered);
            // На части дисков «Kyiv» и «kyiv» — один файл.
            let mut free = free.filter(|name| taken.insert(name.to_lowercase()));
            free.next().unwrap_or(name)
        })
        .collect()
    }

    fn name(&self, table: &Table, row: usize) -> String {
        let sheet = table.sheet();
        let mut name = String::new();
        let mut rest = self.0.as_str();
        while let Some(open) = rest.find('{') {
            name.push_str(&rest[..open]);
            let inside = &rest[open + 1..];
            let Some(close) = inside.find('}') else {
                break;
            };
            let word = &inside[..close];
            match sheet.column(word) {
                Some(column) => name.push_str(sheet.cell(row, column).trim()),
                None if word == NUMBER => name.push_str(&(row + 1).to_string()),
                // Такой колонки нет: опечатку видно в имени.
                None => name.push_str(&rest[open..=open + close + 1]),
            }
            rest = &inside[close + 1..];
        }
        name.push_str(rest);
        let safe: String = name
            .chars()
            .map(|sign| match sign {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                sign if sign.is_control() => ' ',
                sign => sign,
            })
            .take(MOST_LETTERS)
            .collect();
        // Точка в начале спрятала бы файл, а в конце её теряют некоторые системы.
        let safe = safe.trim().trim_matches('.').trim();
        if safe.is_empty() {
            format!("Row {}", row + 1)
        } else {
            safe.to_owned()
        }
    }
}
