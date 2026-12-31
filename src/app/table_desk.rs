//! Таблицы проекта: ввоз, обновление вслед за файлом, вставка из буфера и открытая панель.
//!
//! Файлы читает общий поток [`FileWatch`]; документ меняется здесь обычными командами, поэтому и ввоз, и
//! обновление отменяются.
use super::{
    EditorApp,
    file_dialogs::FilePurpose,
    file_requests::{AskedIn, UseOf},
};
use crate::{
    editor::{DocumentChange, EditorAction, EditorCommand},
    file_watch::{FileNews, FileWatch, Wanted},
    library::CardKey,
    model::{
        ids::TableId,
        project::{CellEdit, TableEdit},
        table::{TableFile, TableSpec},
    },
    state::{last_choice::LastChoice, table_view::CellPlace},
    ui::{
        notices,
        tables::{self, TableAction, TableHealth},
    },
    workspace::PanelId,
};
use anyhow::Context as _;
use media_engine::playback::Wake;
use protocol::VariantId;
use sheets::{Oddity, ReadSheet, Sheet};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(super) struct TableDesk {
    /// `None` — поток не запустили.
    watch: Option<FileWatch<ReadSheet, AskedIn<TableId>>>,
    /// Почему файл сейчас не читается.
    problems: HashMap<PathBuf, String>,
    /// Что показалось странным, когда таблицу читали. Правка ячеек руками этот список снимает. Номера таблиц у веток общие.
    oddities: HashMap<(VariantId, TableId), Vec<Oddity>>,
    /// Таблица стоит на месте таймлайна: спрятанную панель надо показать.
    wants_panel: bool,
}

impl TableDesk {
    /// Номера таблиц у каждого проекта свои: просьбы и пометки прежнего к новому не относятся.
    pub(super) fn forget_project(&mut self) {
        self.oddities.clear();
        self.wants_panel = false;
        if let Some(watch) = &mut self.watch {
            watch.forget_project();
        }
    }
}

/// Таблица ли это, судя по имени файла. Книги Excel и других программ тоже сюда: их ещё не читаем,
/// зато знаем, что посоветовать.
pub(super) fn is_table(path: &Path) -> bool {
    has_extension(path, &EXTENSIONS) || is_workbook(path)
}

fn is_workbook(path: &Path) -> bool {
    has_extension(path, &WORKBOOKS)
}

fn has_extension(path: &Path, known: &[&str]) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|own| known.iter().any(|known| own.eq_ignore_ascii_case(known)))
}

/// Расширения файлов, которые становятся таблицами.
pub(super) const EXTENSIONS: [&str; 2] = ["csv", "tsv"];
/// Книги электронных таблиц. Не настройка: это названия чужих форматов.
const WORKBOOKS: [&str; 5] = ["xlsx", "xlsm", "xls", "ods", "numbers"];

impl EditorApp {
    pub(super) fn start_tables(&mut self, wake: Wake) -> anyhow::Result<()> {
        let every = self.config.background.table_check_interval;
        let watch = FileWatch::start("tables", every, wake, |_, content| {
            sheets::read_file(content).map_err(|error| error.to_string())
        });
        self.tables.watch = Some(watch.context("Не удалось запустить чтение таблиц")?);
        Ok(())
    }

    pub(super) fn import_tables(&mut self, files: Vec<PathBuf>, use_of: UseOf) {
        for file in files {
            self.read_table(file, self.asked_here(None, use_of));
        }
    }

    /// Таблица `table` берётся теперь из файла `file`.
    pub(super) fn relink_table(&mut self, table: TableId, file: &Path) {
        let asked = self.asked_here(Some(table), UseOf::Library);
        self.read_table(file.to_owned(), asked);
    }

    fn read_table(&mut self, file: PathBuf, asked: AskedIn<TableId>) {
        if is_workbook(&file) {
            return self.state.notify(notices::workbook(&file));
        }
        let watch = self.tables.watch.as_ref();
        if !watch.is_some_and(|watch| watch.import(file, asked)) {
            self.state.notify(notices::NO_TABLES);
        }
    }

    /// Следит за файлами таблиц и применяет то, что прочитано.
    pub(super) fn follow_tables(&mut self) {
        if std::mem::take(&mut self.tables.wants_panel) {
            self.workspace.show_panel(PanelId::Timeline);
        }
        let tables = self.controller.document().tables();
        let followed = tables.iter().filter_map(|table| table.followed_file());
        let followed = followed.map(Path::to_owned).collect();
        let is_open_alive = |open: TableId| tables.get(open).is_some();
        // Отмена могла убрать открытую таблицу из проекта.
        if !self.state.tables.open_table().is_none_or(is_open_alive) {
            self.state.tables.close();
        }
        if let Some(watch) = &mut self.tables.watch {
            watch.watch(followed);
        }
        // Пока клип тянут, документ меняет рука: файл подождёт.
        if self.controller.gesture_active() {
            return;
        }
        while let Some(news) = self.tables.watch.as_ref().and_then(FileWatch::news) {
            self.take_table_news(news);
        }
    }

    fn take_table_news(&mut self, news: FileNews<ReadSheet, AskedIn<TableId>>) {
        let FileNews {
            path,
            wanted,
            content,
        } = news;
        let read = match content {
            Ok(read) => read,
            Err(problem) if wanted == Wanted::Watched => {
                self.tables.problems.insert(path, problem);
                return;
            }
            Err(problem) => {
                return self
                    .state
                    .notify(notices::unreadable_table(&path, &problem));
            }
        };
        self.tables.problems.remove(&path);
        match wanted {
            Wanted::Watched => self.update_tables(&path, &read.sheet, &read.oddities),
            Wanted::Import(asked) => self.take_asked_table(&path, read, asked),
        }
    }

    /// Прочитанное ложится в ту ветку, где о нём просили, даже если открыта уже другая.
    fn take_asked_table(&mut self, path: &Path, read: ReadSheet, asked: AskedIn<TableId>) {
        let ReadSheet { sheet, oddities } = read;
        let AskedIn {
            variant,
            turn,
            thing,
        } = asked;
        let is_here = variant == self.controller.variant();
        let file = |is_followed| TableFile {
            path: path.to_string_lossy().into_owned(),
            is_followed,
        };
        let table = match thing {
            Some(table) => {
                let edits = vec![
                    TableEdit::Refill { table, sheet },
                    TableEdit::SetFile {
                        table,
                        file: Some(file(true)),
                    },
                ];
                self.edit_tables_in(variant, edits).then_some(table)
            }
            None => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                let spec = TableSpec {
                    name: name.to_string_lossy().into_owned(),
                    sheet,
                    file: Some(file(self.workspace.settings().tables.follows_file)),
                    mark: None,
                };
                // Таблица открывается на месте таймлайна. Выбрали с тех пор другое — под ней его не прячут.
                if is_here && turn == Some(self.state.choice_turn()) {
                    self.add_table(spec)
                } else {
                    let added = self.add_table_in(variant, spec);
                    if is_here && added.is_some() {
                        self.state.notify(notices::TABLE_IS_READY);
                    }
                    added
                }
            }
        };
        // Отказ уже на экране: ветки или таблицы больше нет.
        let Some(table) = table else { return };
        self.tables.oddities.insert((variant, table), oddities);
        if is_here {
            self.tell_oddities(table);
        } else {
            self.tell_landed_elsewhere(path, variant);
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

    /// Заводит таблицу и открывает её.
    pub(super) fn add_table(&mut self, spec: TableSpec) -> Option<TableId> {
        let is_followed = spec.file.as_ref().is_some_and(|file| file.is_followed);
        let table = self.add_table_in(self.controller.variant(), spec)?;
        self.state.choose_card(CardKey::Table(table));
        self.open_table(table);
        self.state.notify(if is_followed {
            notices::TABLE_FOLLOWS_FILE
        } else {
            notices::TABLE_IS_OPEN
        });
        Some(table)
    }

    fn add_table_in(&mut self, variant: VariantId, spec: TableSpec) -> Option<TableId> {
        let command = EditorCommand::EditTable(TableEdit::Add(spec));
        let done = self.carry_out_at(self.seat_in(variant), command)?;
        match *done.change() {
            DocumentChange::TableAdded { table } => Some(table),
            _ => None,
        }
    }

    pub(super) fn open_table(&mut self, table: TableId) {
        self.state.open_table(table);
        self.tables.wants_panel = true;
    }

    /// На место таблицы возвращается монтаж, и клавиши снова его.
    pub(super) fn close_table(&mut self) {
        self.state.leave_table();
    }

    /// Файл изменился: меняются все таблицы, которые за ним идут.
    fn update_tables(&mut self, path: &Path, sheet: &Sheet, oddities: &[Oddity]) {
        let tables = self.controller.document().tables().iter();
        let followers = tables.filter(|table| table.followed_file() == Some(path));
        let followers: Vec<_> = followers.map(|table| table.id()).collect();
        let variant = self.controller.variant();
        for table in &followers {
            let table = (variant, *table);
            self.tables.oddities.insert(table, oddities.to_vec());
        }
        let tables = self.controller.document().tables().iter();
        let stale =
            tables.filter(|table| table.followed_file() == Some(path) && table.sheet() != sheet);
        let stale: Vec<_> = stale
            .map(|table| (table.id(), table.name().to_owned()))
            .collect();
        for (table, name) in stale {
            let sheet = sheet.clone();
            let rows = sheet.rows().len();
            if self.edit_tables(vec![TableEdit::Refill { table, sheet }]) {
                self.state.notify(notices::table_updated(&name, rows));
                self.tell_oddities(table);
            }
        }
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
        self.tables.problems.get(table.followed_file()?).cloned()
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
