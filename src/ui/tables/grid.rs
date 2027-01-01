//! Ячейки таблицы. Та, где стоит курсор, — обычное поле ввода: клавиши монтажа в нём молчат.
use super::TableAction;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::{keyboard::take_keyboard, number_field::select_all};
use crate::{
    config::AppConfig,
    model::{
        project::{CellEdit, TableEdit},
        table::Table,
    },
    state::table_view::{CellPen, CellPlace, TableView},
    widgets::menu::{menu_row, menu_separator},
};
use egui::{
    Align2, Context, Event, EventFilter, FontId, Id, Key, Margin, Modifiers, Pos2, Rect, Response,
    ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2, WidgetInfo, WidgetType,
};
use sheets::{Reading, is_error};

const ROW_HEIGHT: f32 = 26.0;
/// Колонка с номерами строк.
const NUMBERS_WIDTH: f32 = 44.0;
const COLUMN_WIDTHS: std::ops::RangeInclusive<f32> = 70.0..=280.0;
/// Примерная ширина буквы: колонке нужна прикидка, а не точный замер каждой ячейки.
const LETTER_WIDTH: f32 = 7.0;
/// По стольким строкам прикидывают ширину колонки.
const MEASURED_ROWS: usize = 40;
const INSET: f32 = 8.0;
const LETTERS: f32 = 12.0;

/// Куда уходит курсор после ячейки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Up,
    Down,
    Left,
    Right,
}

pub(super) fn show(
    ui: &mut Ui,
    view: &mut TableView,
    config: &AppConfig,
    table: &Table,
    actions: &mut Vec<TableAction>,
) {
    let sheet = table.sheet();
    let is_locked = table.followed_file().is_some();
    take_paste(ui, view, is_locked, actions);
    let widths = column_widths(table);
    let whole: f32 = NUMBERS_WIDTH + widths.iter().sum::<f32>();
    // Имена колонок — тоже строка: курсор ходит и по ним.
    let count = sheet.rows().len() + 1;
    ScrollArea::both()
        .id_salt("table_cells")
        .auto_shrink(false)
        .show_rows(
            ui,
            ROW_HEIGHT - ui.spacing().item_spacing.y,
            count,
            |list, seen| {
                list.spacing_mut().item_spacing = Vec2::ZERO;
                for line in seen {
                    let size = Vec2::new(whole, ROW_HEIGHT);
                    let (area, _) = list.allocate_exact_size(size, Sense::hover());
                    let row = line.checked_sub(1);
                    row_number(list, area, row, config, table, is_locked, actions);
                    let mut left = area.left() + NUMBERS_WIDTH;
                    for (column, width) in widths.iter().copied().enumerate() {
                        let cell = Rect::from_min_size(
                            Pos2::new(left, area.top()),
                            Vec2::new(width, ROW_HEIGHT),
                        );
                        left += width;
                        if list.is_rect_visible(cell) {
                            let place = CellPlace { row, column };
                            show_cell(list, cell, place, view, config, table, actions);
                        }
                    }
                }
            },
        );
}

/// Скопированные ячейки забираются до полей: одно слово вставит само поле.
fn take_paste(ui: &Ui, view: &TableView, is_locked: bool, actions: &mut Vec<TableAction>) {
    let is_mine = view.pen.is_some() || ui.ctx().memory(|memory| memory.focused().is_none());
    if !is_mine || !ui.rect_contains_pointer(ui.max_rect()) && view.pen.is_none() {
        return;
    }
    let pasted = ui.input_mut(|input| {
        let is_grid = |event: &Event| match event {
            Event::Paste(text) => view.pen.is_none() || text.trim_end().contains(['\t', '\n']),
            _ => false,
        };
        let found = input.events.iter().position(is_grid)?;
        match input.events.remove(found) {
            Event::Paste(text) => Some(text),
            _ => None,
        }
    });
    if let Some(text) = pasted {
        let at = view.pen.as_ref().map(|pen| pen.place);
        // Отказ у таблицы, которая идёт за файлом, объяснит документ.
        let at = if is_locked { None } else { at };
        actions.push(TableAction::Paste { at, text });
    }
}

fn column_widths(table: &Table) -> Vec<f32> {
    let sheet = table.sheet();
    let width = |(column, name): (usize, &String)| {
        let cells = sheet.cells_of(column).take(MEASURED_ROWS);
        let letters = cells
            .chain([name.as_str()])
            .map(|cell| cell.chars().count());
        let longest = letters.max().unwrap_or(0) as f32;
        (longest * LETTER_WIDTH + INSET * 3.0).clamp(*COLUMN_WIDTHS.start(), *COLUMN_WIDTHS.end())
    };
    sheet.columns().iter().enumerate().map(width).collect()
}

fn row_number(
    ui: &Ui,
    area: Rect,
    row: Option<usize>,
    config: &AppConfig,
    table: &Table,
    is_locked: bool,
    actions: &mut Vec<TableAction>,
) {
    let place = area.with_max_x(area.left() + NUMBERS_WIDTH);
    outline(ui, place, config);
    let Some(row) = row else {
        return;
    };
    let name = format!("Row {}", row + 1);
    ui.painter().text(
        place.center(),
        Align2::CENTER_CENTER,
        row + 1,
        FontId::proportional(LETTERS - 1.0),
        config.theme.text_disabled,
    );
    let id = ui.id().with(("table_row", row));
    let response = ui.interact(place, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    if is_locked {
        return;
    }
    response.context_menu(|menu| {
        let edits = [
            (
                "Insert row above",
                CellEdit::InsertRow(row),
                "table.insert_row",
            ),
            (
                "Insert row below",
                CellEdit::InsertRow(row + 1),
                "table.insert_row",
            ),
            ("Delete row", CellEdit::RemoveRow(row), "table.remove_row"),
        ];
        for (label, edit, name) in edits {
            if menu_row(menu, label, config).leads_to(&[name]).clicked() {
                actions.push(cells_of(table, edit));
                menu.close();
            }
        }
    });
}

fn cells_of(table: &Table, edit: CellEdit) -> TableAction {
    let table = table.id();
    TableAction::Edit(TableEdit::Cells { table, edit })
}

fn outline(ui: &Ui, place: Rect, config: &AppConfig) {
    let line = Stroke::new(1.0, config.theme.panel_edge);
    ui.painter().hline(place.x_range(), place.bottom(), line);
    ui.painter().vline(place.right(), place.y_range(), line);
}

fn text_of(table: &Table, place: CellPlace) -> &str {
    let sheet = table.sheet();
    match place.row {
        Some(row) => sheet.cell(row, place.column),
        None => sheet.columns().get(place.column).map_or("", String::as_str),
    }
}

fn show_cell(
    ui: &mut Ui,
    area: Rect,
    place: CellPlace,
    view: &mut TableView,
    config: &AppConfig,
    table: &Table,
    actions: &mut Vec<TableAction>,
) {
    let is_name = place.row.is_none();
    if is_name {
        ui.painter()
            .rect_filled(area, 0.0, config.theme.surface_raised);
    }
    outline(ui, area, config);
    if view.pen.as_ref().is_some_and(|pen| pen.place == place) {
        write_cell(ui, area, view, config, table, actions);
        return;
    }
    let text = text_of(table, place);
    // Числа стоят у правого края: разряд под разрядом.
    let reading = place.row.map(|row| table.reading(row, place.column));
    let is_number = !matches!(reading, None | Some(Reading::Nothing));
    let is_doubtful = matches!(reading, Some(Reading::TwoWays { .. })) || is_error(text);
    let ink = if is_doubtful {
        config.theme.conflict
    } else if is_name {
        config.theme.text_secondary
    } else {
        config.theme.text_primary
    };
    let inner = area.shrink2(Vec2::new(INSET, 0.0));
    let (at, anchor) = if is_number {
        (inner.right_center(), Align2::RIGHT_CENTER)
    } else {
        (inner.left_center(), Align2::LEFT_CENTER)
    };
    let one_line = text.lines().next().unwrap_or_default();
    let font = FontId::proportional(LETTERS);
    ui.painter()
        .with_clip_rect(inner.intersect(ui.clip_rect()))
        .text(at, anchor, one_line, font, ink);
    let id = ui.id().with(("table_cell", place));
    let response = ui.interact(area, id, Sense::click());
    let row = place.row.map_or(0, |row| row + 1);
    let name = format!("Cell {row}:{}", place.column + 1);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, &name);
        info.current_text_value = Some(text.to_owned());
        info
    });
    if table.followed_file().is_some() {
        response
            .on_hover_text("This table follows its file. Turn off Follow the file to edit it here");
        return;
    }
    if is_name {
        column_menu(&response, place.column, view, config, table, actions);
    }
    if response.clicked() {
        start_writing(&response.ctx, view, table, place);
    }
}

fn column_menu(
    response: &Response,
    column: usize,
    view: &mut TableView,
    config: &AppConfig,
    table: &Table,
    actions: &mut Vec<TableAction>,
) {
    response.context_menu(|menu| {
        if menu_row(menu, "Rename column", config)
            .leads_to(&["table.rename_column"])
            .clicked()
        {
            let header = CellPlace { row: None, column };
            start_writing(&menu.ctx().clone(), view, table, header);
            menu.close();
        }
        menu_separator(menu, config);
        if menu_row(menu, "Delete column", config)
            .leads_to(&["table.remove_column"])
            .clicked()
        {
            actions.push(cells_of(table, CellEdit::RemoveColumn(column)));
            menu.close();
        }
    });
}

/// Клавиатуру ячейка забирает сразу, а поле в ней нарисуют в следующем кадре: набранное между этим встаёт вместо прежнего.
fn start_writing(context: &Context, view: &mut TableView, table: &Table, place: CellPlace) {
    let text = text_of(table, place).to_owned();
    let id = pen_id(table, place);
    select_all(context, id, &text);
    take_keyboard(context, id);
    view.pen = Some(CellPen { place, text });
}

fn pen_id(table: &Table, place: CellPlace) -> Id {
    Id::new(("table_pen", table.id(), place))
}

/// Ячейка с курсором. Записывается, когда из неё вышли.
fn write_cell(
    ui: &mut Ui,
    area: Rect,
    view: &mut TableView,
    config: &AppConfig,
    table: &Table,
    actions: &mut Vec<TableAction>,
) {
    let Some(mut pen) = view.pen.take() else {
        return;
    };
    let before = text_of(table, pen.place).to_owned();
    let is_untouched = pen.text == before;
    if is_untouched && let Some(action) = history_keys(ui) {
        actions.push(action);
        view.pen = Some(pen);
        return;
    }
    let step = pressed_step(ui, is_untouched);
    let id = pen_id(table, pen.place);
    let is_new = ui.ctx().memory(|memory| memory.focused()) != Some(id);
    let field = ui.put(
        area.shrink(1.0),
        TextEdit::singleline(&mut pen.text)
            .id(id)
            .font(FontId::proportional(LETTERS))
            .margin(Margin::symmetric(INSET as i8 - 1, 4))
            .vertical_align(egui::Align::Center),
    );
    let field = field.leads_to(match pen.place.row {
        Some(_) => &["table.write_cell"],
        None => &["table.rename_column"],
    });
    let accent = Stroke::new(1.5, config.theme.accent);
    let outside = egui::StrokeKind::Inside;
    ui.painter().rect_stroke(area, 0.0, accent, outside);
    // Поле теряет фокус от щелчка мимо; сразу после перехода фокуса у него ещё нет.
    let has_left = field.lost_focus() && step.is_none();
    if is_new && !has_left {
        focus_whole(ui, &field, &pen.text);
    }
    let is_dropped = ui.input(|input| input.key_pressed(Key::Escape));
    if !is_dropped && (step.is_some() || has_left) && pen.text != before {
        actions.push(written(table, &pen));
    }
    let next = step.and_then(|step| stepped(table, pen.place, step));
    view.pen = match (next, is_dropped || has_left) {
        (_, true) => None,
        (Some(place), false) => {
            start_writing(ui.ctx(), view, table, place);
            view.pen.take()
        }
        (None, false) => Some(pen),
    };
}

fn written(table: &Table, pen: &CellPen) -> TableAction {
    let CellPlace { row, column } = pen.place;
    let text = pen.text.clone();
    cells_of(
        table,
        match row {
            Some(row) => CellEdit::Write { row, column, text },
            None => CellEdit::RenameColumn { column, name: text },
        },
    )
}

/// Отмена, пока в ячейке ничего не печатали, — это отмена правки таблицы.
fn history_keys(ui: &Ui) -> Option<TableAction> {
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) {
            return Some(TableAction::Redo);
        }
        let is_undo = input.consume_key(Modifiers::COMMAND, Key::Z);
        is_undo.then_some(TableAction::Undo)
    })
}

/// Стрелки вбок уводят из ячейки, только пока в ней не печатали: иначе они двигают курсор по буквам.
fn pressed_step(ui: &Ui, is_untouched: bool) -> Option<Step> {
    ui.input_mut(|input| {
        let mut pressed = |modifiers, key| input.consume_key(modifiers, key);
        let (plain, shift) = (Modifiers::NONE, Modifiers::SHIFT);
        if pressed(shift, Key::Tab) || is_untouched && pressed(plain, Key::ArrowLeft) {
            Some(Step::Left)
        } else if pressed(plain, Key::Tab) || is_untouched && pressed(plain, Key::ArrowRight) {
            Some(Step::Right)
        } else if pressed(plain, Key::ArrowUp) || pressed(shift, Key::Enter) {
            Some(Step::Up)
        } else if pressed(plain, Key::ArrowDown) || pressed(plain, Key::Enter) {
            Some(Step::Down)
        } else {
            None
        }
    })
}

/// Соседняя ячейка; у края курсор остаётся на месте.
fn stepped(table: &Table, place: CellPlace, step: Step) -> Option<CellPlace> {
    let CellPlace { row, column } = place;
    let (rows, columns) = (table.sheet().rows().len(), table.sheet().columns().len());
    let next = match step {
        Step::Left => CellPlace {
            row,
            column: column.checked_sub(1)?,
        },
        Step::Right => CellPlace {
            row,
            column: column + 1,
        },
        Step::Up => CellPlace {
            row: row?.checked_sub(1),
            column,
        },
        Step::Down => CellPlace {
            row: Some(row.map_or(0, |row| row + 1)),
            column,
        },
    };
    (next.column < columns && next.row.is_none_or(|row| row < rows)).then_some(next)
}

/// Ставит курсор в поле и выделяет всё: первая буква заменит прежнее, как в Excel.
fn focus_whole(ui: &Ui, field: &Response, text: &str) {
    field.request_focus();
    let filter = EventFilter {
        tab: true,
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    ui.ctx()
        .memory_mut(|memory| memory.set_focus_lock_filter(field.id, filter));
    select_all(ui.ctx(), field.id, text);
}
