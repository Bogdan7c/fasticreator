//! Таблица на месте таймлайна: ячейки правят, вставляют из Excel, а плеер рядом сразу показывает итог.
//!
//! Панель читает документ и возвращает просьбы. Файлы и следит за ними [`crate::app`].
mod checks;
mod grid;
mod rows;

use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::{
        project::{CellEdit, TableEdit},
        table::{Table, TableFile},
    },
    state::{
        UiState,
        row_maker::{RowPlan, TableHalf},
        table_view::CellPlace,
    },
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button, list_button, toggle_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        menu::menu_marked_row,
        segmented::segmented,
    },
};
use egui::{Align, Key, Layout, Popup, PopupCloseBehavior, Stroke, TextEdit, Ui, UiBuilder, Vec2};
use sheets::{DecimalMark, Oddity};
use std::path::PathBuf;

/// Что с таблицей не так.
#[derive(Debug, Clone, Copy, Default)]
pub struct TableHealth<'a> {
    /// Почему файл таблицы сейчас не читается.
    pub problem: Option<&'a str>,
    /// Что показалось странным при чтении.
    pub oddities: &'a [Oddity],
}

/// О чём панель просит за кадр.
#[derive(Debug, Default)]
pub struct TableAnswer {
    pub table: Vec<TableAction>,
    pub rows: Vec<RowAction>,
}

/// Просьбы таблицы.
#[derive(Debug, Clone, PartialEq)]
pub enum TableAction {
    Edit(TableEdit),
    /// Вставленный текст: приложение разберёт его и решит, целая ли это таблица.
    Paste {
        /// Куда вставляют. `None` — курсора в ячейках нет.
        at: Option<CellPlace>,
        text: String,
    },
    Undo,
    Redo,
    /// Выбрать для таблицы другой файл.
    ChooseFile,
    Close,
}

/// Просьбы панели «по одному на строку».
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    /// Ввезти картинки, которые лежат рядом с таблицей.
    Import(Vec<PathBuf>),
    /// Показать файл вместо картинки, которой не нашлось; внутри — слово из ячейки.
    Locate(String),
    MakeClips,
    MakeVideos,
}

const HEADER_HEIGHT: f32 = 40.0;
/// Какую часть ширины занимают ячейки, если рядом есть место для строк.
const CELLS_SHARE: f32 = 0.5;
/// Уже этого панель строк не читается: остаются одни ячейки.
const LEAST_ROWS_WIDTH: f32 = 420.0;
const TABS_WIDTH: f32 = 260.0;
const TABS_HEIGHT: f32 = 28.0;
/// Подсказка в заголовке видна, если после неё остаётся место кнопкам справа.
const HINT_ROOM: f32 = 640.0;
const EDGE: f32 = 12.0;

/// `plan` — проверенные строки для выделенной графики.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    table: &Table,
    health: TableHealth<'_>,
    plan: Option<&RowPlan>,
) -> TableAnswer {
    let mut actions = Vec::new();
    let mut row_actions = Vec::new();
    let is_locked = table.followed_file().is_some();
    ui.add_space(4.0);
    ui.horizontal(|row| {
        row.set_min_height(HEADER_HEIGHT);
        row.add_space(EDGE);
        name_button(row, config, table, &mut actions);
        file_words(row, config, table, health.problem, &mut actions);
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(EDGE);
            let look = ButtonLook::Contrast;
            let ready = Availability::enabled();
            if labelled_button(right, None, "Back to timeline", look, ready, config).clicked() {
                actions.push(TableAction::Close);
            }
            right.add_space(8.0);
            if !is_locked {
                cell_buttons(right, config, table, &mut actions);
            }
            mark_menu(right, config, table, &mut actions);
        });
    });
    checks::show(ui, config, table, health.oddities, &mut actions);
    let is_wide = ui.available_width() * (1.0 - CELLS_SHARE) >= LEAST_ROWS_WIDTH;
    let has_rows = rows::is_offered(table);
    if has_rows && !is_wide {
        half_tabs(ui, &mut state.rows.half, config);
    }
    let room = ui.available_rect_before_wrap();
    let (cells, beside) = match state.rows.half {
        _ if !has_rows => (Some(room), None),
        _ if is_wide => {
            let (cells, beside) = room.split_left_right_at_fraction(CELLS_SHARE);
            (Some(cells), Some(beside))
        }
        TableHalf::Cells => (Some(room), None),
        TableHalf::Rows => (None, Some(room)),
    };
    if let Some(cells) = cells {
        let mut left = ui.new_child(UiBuilder::new().max_rect(cells));
        left.set_clip_rect(cells.intersect(ui.clip_rect()));
        grid::show(&mut left, &mut state.tables, config, table, &mut actions);
    }
    if let Some(beside) = beside {
        if is_wide {
            let line = Stroke::new(1.0, config.theme.panel_edge);
            ui.painter().vline(beside.left(), beside.y_range(), line);
        }
        let inside = beside.shrink2(Vec2::new(EDGE, 4.0));
        let mut right = ui.new_child(UiBuilder::new().max_rect(inside));
        rows::show(
            &mut right,
            &mut state.rows,
            plan,
            config,
            table,
            &mut row_actions,
        );
    }
    ui.advance_cursor_after_rect(room);
    TableAnswer {
        table: actions,
        rows: row_actions,
    }
}

/// В узком окне половины таблицы показывают по очереди.
fn half_tabs(ui: &mut Ui, half: &mut TableHalf, config: &AppConfig) {
    ui.horizontal(|row| {
        row.add_space(EDGE);
        let size = Vec2::new(TABS_WIDTH.min(row.available_width()), TABS_HEIGHT);
        row.allocate_ui(size, |place| {
            let halves = [
                (TableHalf::Cells, "Cells"),
                (TableHalf::Rows, "One per row"),
            ];
            segmented(place, &halves, half, config);
        });
    });
    ui.add_space(4.0);
}

/// Имя таблицы: по щелчку его меняют.
fn name_button(row: &mut Ui, config: &AppConfig, table: &Table, actions: &mut Vec<TableAction>) {
    let words = fonts::strong(table.name(), 13.0, config.theme.text_primary);
    let label = row.add(egui::Label::new(words).sense(egui::Sense::click()));
    let label = label.on_hover_text("Click to rename");
    Popup::menu(&label)
        // Щелчок в поле имени окно не закрывает.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            let id = menu.make_persistent_id(("table-name", table.id()));
            let typed = menu.data(|data| data.get_temp::<String>(id));
            let mut typed = typed.unwrap_or_else(|| table.name().to_owned());
            let field = TextEdit::singleline(&mut typed).id(id).desired_width(220.0);
            let field = menu.add(field).leads_to(&["table.rename"]);
            menu.data_mut(|data| data.insert_temp(id, typed.clone()));
            if field.lost_focus() {
                menu.data_mut(|data| data.remove::<String>(id));
                if !menu.input(|input| input.key_pressed(Key::Escape)) {
                    actions.push(TableAction::Edit(TableEdit::Rename {
                        table: table.id(),
                        name: typed,
                    }));
                }
                menu.close();
            }
        });
}

/// Откуда таблица и идёт ли она за файлом.
fn file_words(
    row: &mut Ui,
    config: &AppConfig,
    table: &Table,
    problem: Option<&str>,
    actions: &mut Vec<TableAction>,
) {
    let theme = &config.theme;
    let Some(file) = table.file() else {
        if row.available_width() >= HINT_ROOM {
            let hint = "Paste cells from Excel or Google Sheets right here";
            row.colored_label(theme.text_secondary, hint);
        }
        return;
    };
    let label = "Follow the file";
    if toggle_switch_with(
        row,
        Selection::of(file.is_followed),
        label,
        Availability::enabled(),
        config,
    )
    .leads_to(&["table.set_file"])
    .clicked()
    {
        actions.push(TableAction::Edit(TableEdit::SetFile {
            table: table.id(),
            file: Some(TableFile {
                is_followed: !file.is_followed,
                ..file.clone()
            }),
        }));
    }
    row.colored_label(theme.text_secondary, label)
        .on_hover_text(format!(
            "{}\nEdit it where it was made, it updates here",
            file.path
        ));
    match problem.filter(|_| file.is_followed) {
        Some(problem) => {
            let words = format!("The file cannot be read: {problem}");
            row.colored_label(theme.accent, words);
            if toggle_button(row, "Locate…", Selection::Normal, config)
                .leads_to(&["table.refresh", "table.set_file"])
                .clicked()
            {
                actions.push(TableAction::ChooseFile);
            }
        }
        None if file.is_followed && row.available_width() >= HINT_ROOM => {
            row.add_space(8.0);
            row.colored_label(
                theme.text_secondary,
                "Edit it where it was made, it updates here",
            );
        }
        None => {}
    }
}

fn cell_buttons(right: &mut Ui, config: &AppConfig, table: &Table, actions: &mut Vec<TableAction>) {
    let sheet = table.sheet();
    let edits = [
        (
            "+ Column",
            CellEdit::AddColumn(String::new()),
            "table.add_column",
        ),
        (
            "+ Row",
            CellEdit::InsertRow(sheet.rows().len()),
            "table.insert_row",
        ),
    ];
    for (label, edit, name) in edits {
        let button = toggle_button(right, label, Selection::Normal, config);
        if button.leads_to(&[name]).clicked() {
            let table = table.id();
            actions.push(TableAction::Edit(TableEdit::Cells { table, edit }));
        }
    }
}

/// Чем отделена дробная часть. Обычно видно по самим числам.
fn mark_menu(right: &mut Ui, config: &AppConfig, table: &Table, actions: &mut Vec<TableAction>) {
    let choices = [
        (None, "Fractions: by the numbers"),
        (Some(DecimalMark::Dot), "Fractions: 1.5"),
        (Some(DecimalMark::Comma), "Fractions: 1,5"),
    ];
    let shown = choices.iter().find(|(mark, _)| *mark == table.mark());
    let label = shown.map_or("", |(_, label)| label);
    let button = list_button(right, label, config);
    Popup::menu(&button).show(|menu| {
        for (mark, label) in choices {
            if menu_marked_row(menu, label, mark == table.mark(), config)
                .leads_to(&["table.set_decimal_mark"])
                .clicked()
            {
                let table = table.id();
                actions.push(TableAction::Edit(TableEdit::SetMark { table, mark }));
            }
        }
    });
    button.on_hover_text("How to read 1,234 when the other numbers of the column do not tell");
}
