//! Какая таблица открыта на месте таймлайна и какую ячейку в ней правят.
use crate::model::ids::TableId;

/// Место в таблице. `row: None` — имя колонки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellPlace {
    pub row: Option<usize>,
    pub column: usize,
}

/// Ячейка, в которой стоит курсор, и её ещё не записанный текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellPen {
    pub place: CellPlace,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct TableView {
    open: Option<TableId>,
    pub pen: Option<CellPen>,
}

impl TableView {
    pub const fn open_table(&self) -> Option<TableId> {
        self.open
    }

    pub(super) fn open(&mut self, table: TableId) {
        if self.open != Some(table) {
            *self = Self {
                open: Some(table),
                pen: None,
            };
        }
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }
}
