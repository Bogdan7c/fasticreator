//! Список того, что в таблице не так: стоит над ячейками, пока вопросы не решены.
use super::{EDGE, TableAction};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::{project::TableEdit, table::Table},
    widgets::{button::toggle_button, control::Selection},
};
use egui::Ui;
use sheets::{DecimalMark, Decimals, NumberFormat, Oddity, Reading, named_rows};

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    table: &Table,
    oddities: &[Oddity],
    actions: &mut Vec<TableAction>,
) {
    unclear_numbers(ui, config, table, actions);
    for oddity in oddities {
        ui.horizontal(|row| {
            row.add_space(EDGE);
            row.colored_label(config.theme.conflict, oddity.to_string());
        });
    }
}

/// Числа, которые можно понять двояко. Ответ один на таблицу, но ясных чисел он не меняет.
fn unclear_numbers(ui: &mut Ui, config: &AppConfig, table: &Table, actions: &mut Vec<TableAction>) {
    let mut unclear = table.two_ways().peekable();
    let Some(&(row, column)) = unclear.peek() else {
        return;
    };
    let Reading::TwoWays {
        with_dot,
        with_comma,
    } = table.reading(row, column)
    else {
        return;
    };
    let rows = unclear.filter(|(_, other)| *other == column);
    let rows: Vec<_> = rows.map(|(row, _)| row).collect();
    let name = table
        .sheet()
        .columns()
        .get(column)
        .map_or("", String::as_str);
    let cell = table.sheet().cell(row, column).trim();
    ui.horizontal(|line| {
        line.add_space(EDGE);
        let words = format!(
            "{} of “{name}”: {cell} can mean two numbers. They are not used until you choose:",
            named_rows(&rows)
        );
        line.colored_label(config.theme.conflict, words);
        for (mark, value) in [
            (DecimalMark::Comma, with_comma),
            (DecimalMark::Dot, with_dot),
        ] {
            let label = spelled(value);
            let button = toggle_button(line, &label, Selection::Normal, config);
            let sign = mark.sign();
            let hint =
                format!("“{sign}” separates the fraction where it is not clear from the numbers");
            let button = button.leads_to(&["table.set_decimal_mark"]);
            if button.on_hover_text(hint).clicked() {
                let table = table.id();
                let mark = Some(mark);
                actions.push(TableAction::Edit(TableEdit::SetMark { table, mark }));
            }
        }
    });
}

/// Число так, чтобы дробь нельзя было принять за тысячи.
fn spelled(value: f64) -> String {
    let format = NumberFormat {
        decimals: if value.fract() == 0.0 {
            Decimals::Exactly(0)
        } else {
            Decimals::Exactly(3)
        },
        ..NumberFormat::default()
    };
    let shown = format.show(value);
    if value.fract() == 0.0 {
        shown
    } else {
        format!("{shown} (a fraction)")
    }
}
