//! «По одному на строку»: что выбрал человек в панели рядом с таблицей. В проект это не пишется.
use crate::model::{
    ids::{ClipId, TableId},
    per_row::{Field, RowFill},
};
use property::Id;
use std::{collections::BTreeMap, path::PathBuf};

/// Что сделать из строк.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowsBecome {
    #[default]
    Clips,
    Videos,
}

/// Какая половина открытой таблицы видна, когда рядом они не помещаются.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TableHalf {
    #[default]
    Cells,
    Rows,
}

#[derive(Debug, Clone, Default)]
pub struct RowMaker {
    pub half: TableHalf,
    pub turns_into: RowsBecome,
    /// Образец имён файлов. `None` — его подбирает редактор.
    pub template: Option<String>,
    /// Строка, которую сейчас показывает плеер.
    pub shown: Option<usize>,
    /// Колонки, выбранные рукой; `None` внутри — оставить ручку, как есть.
    chosen: BTreeMap<(TableId, ClipId), BTreeMap<Id, Option<String>>>,
    /// Файлы, которые показали вместо ненайденных: слово из ячейки → файл.
    pub located: BTreeMap<String, PathBuf>,
}

impl RowMaker {
    pub fn chosen(&self, table: TableId, clip: ClipId) -> BTreeMap<Id, Option<String>> {
        self.chosen.get(&(table, clip)).cloned().unwrap_or_default()
    }

    pub fn choose(&mut self, table: TableId, clip: ClipId, knob: Id, column: Option<String>) {
        let known = self.chosen.entry((table, clip)).or_default();
        known.insert(knob, column);
    }
}

/// Проверенные строки таблицы для выделенной графики. Считает приложение, панель только показывает.
#[derive(Debug, Clone)]
pub struct RowPlan {
    pub clip: ClipId,
    pub fields: Vec<Field>,
    /// Проверенные строки по порядку. Большая таблица проверяется не за один кадр.
    pub rows: Vec<RowFill>,
    pub total: usize,
}

impl RowPlan {
    pub fn is_checked(&self) -> bool {
        self.rows.len() == self.total
    }

    /// Номера строк, из которых можно делать.
    pub fn ready(&self) -> impl Iterator<Item = usize> + '_ {
        let rows = self.rows.iter().enumerate();
        rows.filter(|(_, fill)| fill.is_ready()).map(|(row, _)| row)
    }
}
