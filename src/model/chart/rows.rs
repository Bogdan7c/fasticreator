//! Строки таблицы, которые попадут на диаграмму.
use super::{ChartKind, ChartOrder, ChartSpec, MOST_PARTS};
use crate::model::table::Table;

#[derive(Debug, Clone, PartialEq)]
pub struct ChartRow {
    pub name: String,
    pub value: f64,
}

/// Строки по порядку показа. Те, где не число, пропущены.
pub fn chart_rows(spec: &ChartSpec, table: &Table) -> Vec<ChartRow> {
    let sheet = table.sheet();
    let Some(values) = sheet.column(&spec.values) else {
        return Vec::new();
    };
    let names = sheet.column(&spec.names);
    let numbers = table.numbers_of(values).into_iter().enumerate();
    let rows = numbers.filter_map(|(row, value)| {
        Some(ChartRow {
            name: names.map_or("", |names| sheet.cell(row, names)).to_owned(),
            value: value?,
        })
    });
    // Доли целого отрицательными не бывают.
    let mut rows: Vec<_> = rows
        .filter(|row| spec.kind != ChartKind::Donut || row.value > 0.0)
        .collect();
    match spec.order {
        ChartOrder::AsInTable => {}
        ChartOrder::LargestFirst => {
            rows.sort_by(|one, other| other.value.total_cmp(&one.value));
        }
        ChartOrder::SmallestFirst => {
            rows.sort_by(|one, other| one.value.total_cmp(&other.value));
        }
    }
    rows.truncate(spec.most.clamp(1, MOST_PARTS));
    rows
}

/// Номера строк, где вместо числа что-то другое. Пустая ячейка — не ошибка.
pub fn spoiled_rows(spec: &ChartSpec, table: &Table) -> Vec<usize> {
    let sheet = table.sheet();
    let Some(values) = sheet.column(&spec.values) else {
        return Vec::new();
    };
    let numbers = table.numbers_of(values).into_iter().enumerate();
    let spoiled = numbers
        .filter(|(row, value)| value.is_none() && !sheet.cell(*row, values).trim().is_empty());
    spoiled.map(|(row, _)| row).collect()
}

/// Какие колонки взять новой диаграмме: числа — первая, где их большинство, имена — первая, где их нет.
pub fn usual_columns(table: &Table) -> (String, String) {
    let sheet = table.sheet();
    let is_numeric = |column: usize| {
        let written = sheet
            .cells_of(column)
            .filter(|cell| !cell.trim().is_empty());
        let numbers = table.numbers_of(column).into_iter().flatten().count();
        numbers > 0 && numbers * 2 > written.count()
    };
    let kinds: Vec<bool> = (0..sheet.columns().len()).map(is_numeric).collect();
    let named = kinds.iter().position(|is_numeric| !is_numeric);
    // Все колонки числовые: имена — это первая, например годы.
    let names = named.unwrap_or(0);
    let others = kinds.iter().enumerate();
    let mut others = others.filter(|(column, is_numeric)| **is_numeric && *column != names);
    let values = others.next().map_or(names, |(column, _)| column);
    let name_of = |column: usize| sheet.columns().get(column).cloned().unwrap_or_default();
    (name_of(names), name_of(values))
}
