//! Таблицы проекта глазами окна: ввоз, вставка из буфера и открытая панель.
//!
//! Читают файлы, следят за ними и правят документ службы `table.import` и `table.refresh`: [`pages`](crate::session::services::media::pages). Здесь — что они нашли
//! странного, и слова.
use super::{
    EditorApp, asked_files::Imported, file_dialogs::FilePurpose, file_requests::UseOf,
    window_controller::DoneWork,
};
use crate::{
    editor::{EditorAction, EditorCommand},
    library::CardKey,
    model::{
        ids::TableId,
        project::{CellEdit, TableEdit},
    },
    session::services::media::pages::{
        CHANGED,
        tables::{IMPORT, ODDITIES, REFRESH, TABLE, TableRefreshInput},
    },
    state::{
        last_choice::{ChoiceTurn, LastChoice},
        table_view::CellPlace,
    },
    ui::{
        notices,
        tables::{self, TableAction, TableHealth},
    },
    workspace::PanelId,
};
use operations::wire::ids::Numbered as _;
use protocol::{Value, VariantId};
use serde::Deserialize as _;
use sheets::{Oddity, ReadSheet};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct TableDesk {
    /// Что показалось странным, когда таблицу читали. Правка ячеек руками этот список снимает. Номера таблиц у веток общие.
    oddities: HashMap<(VariantId, TableId), Vec<Oddity>>,
    /// Таблица стоит на месте таймлайна: спрятанную панель надо показать.
    wants_panel: bool,
}

impl TableDesk {
    /// Номера таблиц у каждого проекта свои: пометки прежнего к новому не относятся.
    pub(super) fn forget_project(&mut self) {
        self.oddities.clear();
        self.wants_panel = false;
    }
}

fn table_in(told: &Value) -> Option<TableId> {
    TableId::of_name(&told[TABLE].as_str()?.parse().ok()?)
}

impl EditorApp {
    pub(super) fn import_tables(&mut self, files: Vec<PathBuf>, use_of: UseOf) {
        // Совет о книге дают сразу: читать её незачем.
        let (books, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| sheets::is_workbook(file));
        self.ask_to_import(Imported::Tables, files, self.asked_here(use_of));
        for book in books {
            self.state.notify(notices::workbook(&book));
        }
    }

    /// Таблица `table` берётся теперь из файла `file`.
    pub(super) fn relink_table(&mut self, table: TableId, file: &Path) {
        if sheets::is_workbook(file) {
            return self.state.notify(notices::workbook(file));
        }
        self.ask_for_other_file(REFRESH, file, |path, variant| {
            TableRefreshInput::from_file(table, path, variant)
        });
    }

    /// Таблица, о которой просил человек, легла в открытую ветку. Открывается она на месте таймлайна: выбрали с тех пор другое — под ней его не прячут.
    pub(super) fn show_new_file_of_table(&mut self, turn: Option<ChoiceTurn>, told: &Value) {
        let Some(table) = self.note_oddities(self.controller.variant(), told) else {
            return;
        };
        if turn == Some(self.state.choice_turn()) {
            self.show_new_table(table);
        } else {
            self.state.notify(notices::TABLE_IS_READY);
        }
        self.tell_oddities(table);
    }

    /// Запоминает, что в таблице показалось странным.
    fn note_oddities(&mut self, variant: VariantId, told: &Value) -> Option<TableId> {
        let table = table_in(told)?;
        let oddities = Vec::<Oddity>::deserialize(&told[ODDITIES]);
        let oddities = oddities.unwrap_or_else(|error| {
            eprintln!("Странности таблицы не разобрать: {error}");
            Vec::new()
        });
        self.tables.oddities.insert((variant, table), oddities);
        Some(table)
    }

    /// Таблицу прочитали, кто бы об этом ни просил. Вслед за файлом она изменилась в открытой ветке — говорят и об этом.
    pub(super) fn follow_read_table(&mut self, done: &DoneWork) {
        let Some(variant) = done.variant else { return };
        let Some(table) = self.note_oddities(variant, &done.told) else {
            return;
        };
        let is_import = done.kind == IMPORT;
        if is_import || variant != self.controller.variant() || done.told[CHANGED] != true {
            return;
        }
        let renewed = self.controller.document().tables().get(table);
        if let Some(renewed) = renewed {
            let rows = renewed.sheet().rows().len();
            let words = notices::table_updated(renewed.name(), rows);
            self.state.notify(words);
            self.tell_oddities(table);
        }
    }

    /// Раз в кадр: жива ли открытая таблица и видна ли её панель.
    pub(super) fn follow_tables(&mut self) {
        if std::mem::take(&mut self.tables.wants_panel) {
            self.workspace.show_panel(PanelId::Timeline);
        }
        let tables = self.controller.document().tables();
        let is_alive = |open: TableId| tables.get(open).is_some();
        // Отмена могла убрать открытую таблицу из проекта.
        if !self.state.tables.open_table().is_none_or(is_alive) {
            self.state.tables.close();
        }
    }

    /// Говорит, что таблицу прочитали не без вопросов: сам список стоит над ячейками.
    fn tell_oddities(&mut self, table: TableId) {
        let own = (self.controller.variant(), table);
        let odd = self.tables.oddities.get(&own).map_or(0, Vec::len);
        let unclear = self.controller.document().tables().get(table);
        let unclear = unclear.is_some_and(|table| table.two_ways().next().is_some());
        if odd > 0 || unclear {
            self.state.notify(notices::TABLE_IS_ODD);
        }
    }

    /// Таблица, которую завела проверка. Сам человек заводит их из файла.
    #[cfg(test)]
    pub(super) fn add_table(&mut self, spec: crate::model::table::TableSpec) -> Option<TableId> {
        let added = self.changed_by(EditorCommand::EditTable(TableEdit::Add(spec)))?;
        let crate::editor::DocumentChange::TableAdded { table } = *added.change() else {
            return None;
        };
        self.show_new_table(table);
        Some(table)
    }

    fn show_new_table(&mut self, table: TableId) {
        let known = self.controller.document().tables().get(table);
        let is_followed = known.is_some_and(|own| own.followed_file().is_some());
        self.state.choose_card(CardKey::Table(table));
        self.open_table(table);
        self.state.notify(if is_followed {
            notices::TABLE_FOLLOWS_FILE
        } else {
            notices::TABLE_IS_OPEN
        });
    }

    pub(super) fn open_table(&mut self, table: TableId) {
        self.state.open_table(table);
        self.tables.wants_panel = true;
    }

    /// На место таблицы возвращается монтаж, и клавиши снова его.
    pub(super) fn close_table(&mut self) {
        self.state.leave_table();
    }

    fn edit_tables(&mut self, edits: Vec<TableEdit>) -> bool {
        self.edit_tables_in(self.controller.variant(), edits)
    }

    /// Несколько правок одним шагом отмены. `false` — документ отказал, причина уже на экране.
    fn edit_tables_in(&mut self, variant: VariantId, edits: Vec<TableEdit>) -> bool {
        let commands = edits.into_iter().map(EditorCommand::EditTable).collect();
        let seat = self.seat_in(variant);
        self.carry_out_at(seat, EditorCommand::Group(commands))
            .is_some()
    }

    /// Рисует открытую таблицу. `false` — таблица закрыта, и место за таймлайном.
    pub(super) fn show_open_table(&mut self, ui: &mut egui::Ui) -> bool {
        let problem = self.problem_of_open_table();
        let variant = self.controller.variant();
        let tables = self.controller.document().tables();
        let open = self.state.tables.open_table();
        let Some(table) = open.and_then(|open| tables.get(open)) else {
            return false;
        };
        if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|input| input.pointer.any_pressed())
        {
            self.state.choose_table_cells();
        }
        self.state.see(LastChoice::TableCells);
        let oddities = self.tables.oddities.get(&(variant, table.id()));
        let health = TableHealth {
            problem: problem.as_deref(),
            oddities: oddities.map_or(&[], Vec::as_slice),
        };
        let plan = self.rows.plan();
        let answer = tables::show(ui, &mut self.state, &self.config, table, health, plan);
        self.apply_table_actions(answer.table);
        self.apply_row_actions(answer.rows);
        true
    }

    fn problem_of_open_table(&self) -> Option<String> {
        let tables = self.controller.document().tables();
        let table = tables.get(self.state.tables.open_table()?)?;
        let refusal = self.engine_ports.pages().trouble(table.followed_file()?)?;
        Some(notices::file_trouble_text(&refusal))
    }

    pub(super) fn apply_table_actions(&mut self, actions: Vec<TableAction>) {
        for action in actions {
            let Some(table) = self.state.tables.open_table() else {
                return;
            };
            match action {
                TableAction::Edit(edit) => {
                    if matches!(edit, TableEdit::Cells { .. }) {
                        // Номера строк в списке после правки были бы уже не те.
                        let variant = self.controller.variant();
                        self.tables.oddities.remove(&(variant, table));
                    }
                    self.edit_tables(vec![edit]);
                }
                TableAction::Paste { at, text } => self.paste_cells(table, at, &text),
                TableAction::Undo => self.apply_actions(vec![EditorAction::Undo]),
                TableAction::Redo => self.apply_actions(vec![EditorAction::Redo]),
                TableAction::ChooseFile => self.ask_for_file(FilePurpose::RelinkTable(table)),
                TableAction::Close => self.close_table(),
            }
        }
    }

    /// Вставка с первого имени колонки или без курсора — это другая таблица целиком, вместе с именами.
    fn paste_cells(&mut self, table: TableId, at: Option<CellPlace>, text: &str) {
        let is_whole = at.is_none_or(|place| place.row.is_none() && place.column == 0);
        let cells = sheets::read_grid(text);
        if cells.is_empty() {
            self.state.notify(notices::PASTE_IS_NOT_CELLS);
            return;
        }
        let variant = self.controller.variant();
        self.tables.oddities.remove(&(variant, table));
        let edit = if is_whole {
            match sheets::read_cells(text) {
                Ok(ReadSheet { sheet, oddities }) => {
                    self.tables.oddities.insert((variant, table), oddities);
                    CellEdit::Replace(sheet)
                }
                Err(_) => return self.state.notify(notices::PASTE_IS_NOT_CELLS),
            }
        } else {
            let place = at.unwrap_or(CellPlace {
                row: None,
                column: 0,
            });
            CellEdit::Paste {
                row: place.row.unwrap_or(0),
                column: place.column,
                cells,
            }
        };
        self.state.tables.pen = None;
        self.edit_tables(vec![TableEdit::Cells { table, edit }]);
        self.tell_oddities(table);
    }
}
