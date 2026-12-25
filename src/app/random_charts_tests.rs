//! Случайная жизнь диаграмм: таблицу правят, настройки меняют, а содержимое открывают и портят руками.
use super::super::editing_tests::{Window, seconds};
use super::Dice;
use crate::{
    editor::{CompoundEdit, EditorCommand},
    model::{
        chart::{ChartKind, ChartLabels, ChartOrder, ChartSpec, Growth, usual_columns},
        ids::{CompoundId, TableId},
        project::{CellEdit, Material, SourceEdit, TableEdit},
        repaint::Shade,
        table::TableSpec,
        time::Time,
    },
};

/// Правит случайную диаграмму или её таблицу. Пока их нет, заводит первую.
pub(super) fn edit_chart(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let tables: Vec<TableId> = document.tables().iter().map(|table| table.id()).collect();
    let charts = document.compounds().iter();
    let charts: Vec<(CompoundId, ChartSpec)> = charts
        .filter_map(|entry| Some((entry.id(), entry.chart()?.spec.clone())))
        .collect();
    if tables.is_empty() {
        return add_table(window);
    }
    let table = dice.pick(&tables);
    if charts.is_empty() {
        return add_chart(window, dice, table);
    }
    let (chart, spec) = charts[dice.roll(charts.len())].clone();
    match dice.roll(12) {
        0 => add_chart(window, dice, table),
        1 => {
            let place = Material::Compound(chart);
            window.app().place_material(place, SourceEdit::Connect);
            window.settle();
            format!("place chart {chart:?}")
        }
        2 => apply(window, EditorCommand::EditTable(TableEdit::Remove(table))),
        3..=6 => {
            let spec = Box::new(changed(spec, dice));
            let compound = chart;
            apply(
                window,
                EditorCommand::Compound(CompoundEdit::EditChart { compound, spec }),
            )
        }
        _ => {
            let edit = cell_edit(dice);
            apply(
                window,
                EditorCommand::EditTable(TableEdit::Cells { table, edit }),
            )
        }
    }
}

fn add_table(window: &mut Window) -> String {
    let cells = "City\tPeople\tArea\nKyiv\t2 950 000\t839\nLviv\t717000\t182\nOdesa\t-5\t162";
    let spec = TableSpec {
        name: "Cities".to_owned(),
        sheet: sheets::read_cells(cells).unwrap(),
        ..TableSpec::default()
    };
    apply(window, EditorCommand::EditTable(TableEdit::Add(spec)))
}

fn add_chart(window: &mut Window, dice: &mut Dice, table: TableId) -> String {
    let document = window.app().document();
    let (names, values) = document.tables().get(table).map(usual_columns).unwrap();
    let series = vec![Shade([255, 122, 61]), Shade([230, 230, 234])];
    let kind = dice.pick(&ChartKind::ALL);
    let spec = ChartSpec {
        table: Some(table),
        names,
        values,
        ..ChartSpec::fitting(kind, document.settings().frame_size(), series)
    };
    let edit = CompoundEdit::AddChart {
        name: "Chart".to_owned(),
        spec: Box::new(spec),
        length: seconds(3.0),
    };
    let told = apply(window, EditorCommand::Compound(edit));
    let added = window.app().document().compounds().iter().last();
    if let Some(chart) = added.map(|entry| entry.id()) {
        let place = Material::Compound(chart);
        window.app().place_material(place, SourceEdit::Connect);
        window.settle();
    }
    told
}

fn changed(spec: ChartSpec, dice: &mut Dice) -> ChartSpec {
    let seconds = |dice: &mut Dice, most: f32| seconds(f64::from(dice.between(0.0, most)));
    match dice.roll(6) {
        0 => ChartSpec {
            kind: dice.pick(&ChartKind::ALL),
            ..spec
        },
        1 => ChartSpec {
            order: dice.pick(&[ChartOrder::LargestFirst, ChartOrder::SmallestFirst]),
            ..spec
        },
        2 => ChartSpec {
            growth: (dice.roll(3) > 0).then(|| Growth {
                length: seconds(dice, 6.0),
                step: seconds(dice, 1.0),
            }),
            ..spec
        },
        3 => ChartSpec {
            labels: dice.pick(&[ChartLabels::Shares, ChartLabels::Nothing]),
            ..spec
        },
        4 => ChartSpec {
            values: dice.pick(&["Area", "People", "Lost"]).to_owned(),
            most: dice.roll(5),
            ..spec
        },
        _ => ChartSpec {
            width: dice.between(-10.0, 3000.0),
            gap: dice.between(0.0, 90.0),
            text_size: dice.between(0.0, 120.0),
            growth: spec.growth.map(|growth| Growth {
                step: Time::ZERO,
                ..growth
            }),
            ..spec
        },
    }
}

fn cell_edit(dice: &mut Dice) -> CellEdit {
    let row = dice.roll(6);
    let column = dice.roll(3);
    let text = dice
        .pick(&["12", "0", "", "none", "1 500 000", "-40", "3.5"])
        .to_owned();
    match dice.roll(8) {
        0 => CellEdit::InsertRow(row),
        1 => CellEdit::RemoveRow(row),
        2 => CellEdit::RenameColumn {
            column,
            name: dice.pick(&["People", "Area", "Residents"]).to_owned(),
        },
        3 => CellEdit::RemoveColumn(column),
        4 => CellEdit::Paste {
            row,
            column: 0,
            cells: vec![vec!["Dnipro".to_owned(), text]; dice.roll(4) + 1],
        },
        _ => CellEdit::Write { row, column, text },
    }
}

/// Отказ — тоже ответ.
fn apply(window: &mut Window, command: EditorCommand) -> String {
    let told = format!("{command:?}");
    window.app().apply_command(command);
    window.settle();
    told
}
