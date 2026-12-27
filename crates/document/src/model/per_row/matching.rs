//! Какую колонку взять ручке, если человек не выбрал сам.
use super::{Field, is_fillable};
use crate::model::{
    outside::{FaceKnob, OutsideValue},
    table::Table,
};
use property::Id;
use std::collections::BTreeMap;

/// Расширения, по которым в колонке узнают картинки.
const PICTURES: [&str; 12] = [
    "jpg", "jpeg", "png", "webp", "gif", "tif", "tiff", "bmp", "avif", "heic", "mp4", "mov",
];

/// Подходит ли ручке колонка с этим номером.
type Rule<'a> = &'a dyn Fn(&FaceKnob, usize) -> bool;

/// Поля графики с колонками. `chosen` — что выбрал человек: `None` внутри значит «оставить, как есть».
///
/// Остальным колонка подбирается по имени, потом по содержимому: графику обычно собирают на примере одной из
/// строк, и её слова уже стоят внутри. Одна колонка достаётся сама только одной ручке.
pub fn matched_columns(
    face: &[FaceKnob],
    table: &Table,
    chosen: &BTreeMap<Id, Option<String>>,
) -> Vec<Field> {
    let sheet = table.sheet();
    let mut fields: Vec<Field> = face
        .iter()
        .filter(|knob| is_fillable(knob))
        .map(|knob| Field {
            knob: knob.clone(),
            column: chosen
                .get(&knob.id)
                .and_then(|name| sheet.column(name.as_ref()?)),
        })
        .collect();
    let mut taken: Vec<usize> = fields.iter().filter_map(|field| field.column).collect();
    let rules: [Rule<'_>; 3] = [
        &|knob, column| is_same(&knob.name, &sheet.columns()[column]),
        &|knob, column| match &knob.home {
            OutsideValue::Words(home) => {
                !home.trim().is_empty() && sheet.cells_of(column).any(|cell| is_same(cell, home))
            }
            _ => false,
        },
        &|knob, column| {
            matches!(knob.home, OutsideValue::Picture(_)) && names_pictures(table, column)
        },
    ];
    for fits in rules {
        for field in &mut fields {
            if field.column.is_some() || chosen.contains_key(&field.knob.id) {
                continue;
            }
            let mut free = (0..sheet.columns().len()).filter(|column| !taken.contains(column));
            field.column = free.find(|column| fits(&field.knob, *column));
            taken.extend(field.column);
        }
    }
    fields
}

fn is_same(one: &str, other: &str) -> bool {
    one.trim().to_lowercase() == other.trim().to_lowercase()
}

/// Похожи ли ячейки колонки на имена файлов. Хватает первой заполненной.
fn names_pictures(table: &Table, column: usize) -> bool {
    let mut cells = table.sheet().cells_of(column).map(str::trim);
    let first = cells.find(|cell| !cell.is_empty());
    let extension = first.and_then(|cell| cell.rsplit_once('.'));
    extension.is_some_and(|(_, extension)| PICTURES.contains(&extension.to_lowercase().as_str()))
}
