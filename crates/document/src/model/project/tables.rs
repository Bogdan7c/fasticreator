//! Правки таблиц проекта.
use super::{ClipOpError, EditOutcome, Project};
use crate::model::{
    ids::TableId,
    knowledge::Knowledge,
    table::{Table, TableFile, TableSpec, Tables},
};
use sheets::{DecimalMark, Sheet};

#[derive(Debug, Clone, PartialEq)]
pub enum TableEdit {
    Add(TableSpec),
    Remove(TableId),
    Rename {
        table: TableId,
        name: String,
    },
    /// Все ячейки сразу: изменился файл или вставили другую таблицу.
    Refill {
        table: TableId,
        sheet: Sheet,
    },
    /// Взять другой файл, перестать за ним следить или забыть о нём.
    SetFile {
        table: TableId,
        file: Option<TableFile>,
    },
    SetMark {
        table: TableId,
        mark: Option<DecimalMark>,
    },
    Cells {
        table: TableId,
        edit: CellEdit,
    },
}

/// Правка ячеек руками.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CellEdit {
    Write {
        row: usize,
        column: usize,
        text: String,
    },
    /// Другая таблица целиком, вместе с именами колонок.
    Replace(Sheet),
    /// Скопированный кусок другой таблицы, начиная с этой ячейки.
    Paste {
        row: usize,
        column: usize,
        cells: Vec<Vec<String>>,
    },
    /// Пустая строка перед строкой с этим номером.
    InsertRow(usize),
    RemoveRow(usize),
    AddColumn(String),
    RenameColumn {
        column: usize,
        name: String,
    },
    RemoveColumn(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableOutcome {
    Added(TableId),
    Edited(EditOutcome),
}

impl Project {
    pub const fn tables(&self) -> &Tables {
        &self.tables
    }

    pub(crate) fn edit_table(
        &mut self,
        edit: TableEdit,
        knowledge: &Knowledge,
    ) -> Result<TableOutcome, ClipOpError> {
        let before = self.tables.clone();
        let renamed = self.renamed_column(&edit);
        match edit {
            TableEdit::Add(mut spec) => {
                spec.name = self.free_table_name(&spec.name);
                let id = self.ids.table();
                self.tables.put(id, spec);
                return Ok(TableOutcome::Added(id));
            }
            TableEdit::Remove(table) => {
                if !self.tables.remove(table) {
                    return Err(ClipOpError::TableNotFound);
                }
                self.unlink_charts(table);
            }
            TableEdit::Rename { table, name } => {
                let known = self.tables.get(table).ok_or(ClipOpError::TableNotFound)?;
                // Стёртое имя — это отказ от правки, а не безымянная таблица.
                if !name.trim().is_empty() && name.trim() != known.name() {
                    let name = self.free_table_name(&name);
                    self.change_table(table, |spec| spec.name = name)?;
                }
            }
            TableEdit::Refill { table, sheet } => {
                self.change_table(table, |spec| spec.sheet = sheet)?;
            }
            TableEdit::SetFile { table, file } => {
                self.change_table(table, |spec| spec.file = file)?;
            }
            TableEdit::SetMark { table, mark } => {
                self.change_table(table, |spec| spec.mark = mark)?;
            }
            TableEdit::Cells { table, edit } => self.edit_cells(table, edit)?,
        }
        if let Some((table, was, column)) = renamed {
            self.rename_chart_column(table, &was, column);
        }
        let is_changed = self.tables != before;
        if is_changed {
            self.refresh_charts(knowledge)?;
        }
        let outcome = EditOutcome::of(is_changed);
        Ok(TableOutcome::Edited(outcome))
    }

    /// Колонку переименовывают: диаграммы находят её по имени.
    fn renamed_column(&self, edit: &TableEdit) -> Option<(TableId, String, usize)> {
        let TableEdit::Cells {
            table,
            edit: CellEdit::RenameColumn { column, .. },
        } = edit
        else {
            return None;
        };
        let name = self.tables.get(*table)?.sheet().columns().get(*column)?;
        Some((*table, name.clone(), *column))
    }

    /// Таблицы больше нет: диаграммы остаются с тем, что нарисовано.
    fn unlink_charts(&mut self, table: TableId) {
        let charts: Vec<_> = self.compounds().iter().map(|entry| entry.id()).collect();
        for chart in charts {
            self.change_chart(chart, |chart| {
                if chart.spec.table == Some(table) {
                    chart.spec.table = None;
                }
            });
        }
    }

    fn rename_chart_column(&mut self, table: TableId, was: &str, column: usize) {
        let known = self.tables.get(table).map(Table::sheet);
        let Some(now) = known.and_then(|sheet| sheet.columns().get(column)).cloned() else {
            return;
        };
        let charts: Vec<_> = self.compounds().iter().map(|entry| entry.id()).collect();
        for chart in charts {
            self.change_chart(chart, |chart| {
                if chart.spec.table != Some(table) {
                    return;
                }
                for name in [&mut chart.spec.names, &mut chart.spec.values] {
                    if name == was {
                        name.clone_from(&now);
                    }
                }
            });
        }
    }

    fn change_table<T>(
        &mut self,
        table: TableId,
        change: impl FnOnce(&mut TableSpec) -> T,
    ) -> Result<T, ClipOpError> {
        let changed = self.tables.change(table, change);
        changed.ok_or(ClipOpError::TableNotFound)
    }

    fn edit_cells(&mut self, table: TableId, edit: CellEdit) -> Result<(), ClipOpError> {
        let known = self.tables.get(table).ok_or(ClipOpError::TableNotFound)?;
        if known.followed_file().is_some() {
            return Err(ClipOpError::TableFollowsFile);
        }
        let done = self.change_table(table, |spec| {
            let sheet = &mut spec.sheet;
            match edit {
                CellEdit::Write { row, column, text } => sheet.write(row, column, &text),
                CellEdit::Replace(other) => {
                    *sheet = other;
                    true
                }
                CellEdit::Paste { row, column, cells } => sheet.paste(row, column, &cells),
                CellEdit::InsertRow(at) => sheet.insert_row(at),
                CellEdit::RemoveRow(at) => sheet.remove_row(at),
                CellEdit::AddColumn(name) => sheet.add_column(&name),
                CellEdit::RenameColumn { column, name } => {
                    sheet.rename_column(column, &name).is_some()
                }
                CellEdit::RemoveColumn(at) => sheet.remove_column(at),
            }
        })?;
        // Чужих мест окно не предлагает: отказать таблица может только потому, что полна.
        done.then_some(()).ok_or(ClipOpError::TableFull)
    }

    /// Возвращает таблицу из файла проекта с её прежним номером.
    pub(super) fn restore_table(&mut self, id: TableId, spec: TableSpec) {
        self.tables.put(id, spec);
    }

    pub(super) fn free_table_name(&self, wanted: &str) -> String {
        let wanted = wanted.trim();
        let base = if wanted.is_empty() { "Table" } else { wanted };
        let is_taken = |name: &String| self.tables.iter().any(|table| table.name() == name);
        let numbered = (2..).map(|number| format!("{base} {number}"));
        let mut names = std::iter::once(base.to_owned()).chain(numbered);
        names
            .find(|name| !is_taken(name))
            .unwrap_or_else(|| base.to_owned())
    }
}
