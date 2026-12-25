//! Таблица на месте таймлайна: ячейки правят, вставляют из Excel, а плеер рядом сразу показывает итог.
//!
//! Панель читает документ и возвращает просьбы. Файлы и следит за ними [`crate::app`].
mod grid;

use crate::{
    config::AppConfig,
    model::{
        project::{CellEdit, TableEdit},
        table::{Table, TableFile},
    },
    state::{UiState, table_view::CellPlace},
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button, list_button, toggle_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        menu::menu_marked_row,
    },
};
use egui::{Align, Key, Layout, Popup, PopupCloseBehavior, TextEdit, Ui};
use sheets::DecimalMark;

/// Просьбы панели.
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

const HEADER_HEIGHT: f32 = 40.0;
const EDGE: f32 = 12.0;

/// `problem` — почему файл таблицы сейчас не читается.
pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    table: &Table,
    problem: Option<&str>,
) -> Vec<TableAction> {
    let mut actions = Vec::new();
    let is_locked = table.followed_file().is_some();
    ui.add_space(4.0);
    ui.horizontal(|row| {
        row.set_min_height(HEADER_HEIGHT);
        row.add_space(EDGE);
        name_button(row, config, table, &mut actions);
        file_words(row, config, table, problem, &mut actions);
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
    grid::show(ui, &mut state.tables, config, table, &mut actions);
    actions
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
            let field = menu.add(TextEdit::singleline(&mut typed).id(id).desired_width(220.0));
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
        row.colored_label(
            theme.text_secondary,
            "Paste cells from Excel or Google Sheets right here",
        );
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
        .on_hover_text(&file.path);
    match problem.filter(|_| file.is_followed) {
        Some(problem) => {
            let words = format!("The file cannot be read: {problem}");
            row.colored_label(theme.accent, words);
            if toggle_button(row, "Locate…", Selection::Normal, config).clicked() {
                actions.push(TableAction::ChooseFile);
            }
        }
        None if file.is_followed => {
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
        ("+ Column", CellEdit::AddColumn(String::new())),
        ("+ Row", CellEdit::InsertRow(sheet.rows().len())),
    ];
    for (label, edit) in edits {
        if toggle_button(right, label, Selection::Normal, config).clicked() {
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
            if menu_marked_row(menu, label, mark == table.mark(), config).clicked() {
                let table = table.id();
                actions.push(TableAction::Edit(TableEdit::SetMark { table, mark }));
            }
        }
    });
    button.on_hover_text("How this table writes 1½. Change it if 1,234 is read wrong");
}
