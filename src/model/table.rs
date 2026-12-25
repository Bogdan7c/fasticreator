//! Таблицы проекта: по ним рисуют диаграммы и делают по клипу или по ролику на строку.
//!
//! Ячейки живут в самом проекте. Файл рядом нужен, только чтобы следить за его правками: потеряется файл —
//! диаграммы останутся.
use crate::model::ids::TableId;
use sheets::{DecimalMark, NumberReader, Sheet};
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// Файл, из которого взята таблица.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableFile {
    pub path: String,
    /// Менять ли таблицу вслед за файлом. Пока это так, ячейки руками не правят: файл затёр бы правку.
    pub is_followed: bool,
}

/// Таблица, которую заводят в проекте.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableSpec {
    pub name: String,
    pub sheet: Sheet,
    pub file: Option<TableFile>,
    /// Чем отделена дробная часть чисел. `None` — видно по самим числам колонки.
    pub mark: Option<DecimalMark>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    id: TableId,
    spec: TableSpec,
}

impl Table {
    pub const fn id(&self) -> TableId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.spec.name
    }

    pub const fn sheet(&self) -> &Sheet {
        &self.spec.sheet
    }

    pub const fn file(&self) -> Option<&TableFile> {
        self.spec.file.as_ref()
    }

    pub const fn mark(&self) -> Option<DecimalMark> {
        self.spec.mark
    }

    /// Файл, за которым таблица идёт.
    pub fn followed_file(&self) -> Option<&Path> {
        let file = self.file().filter(|file| file.is_followed)?;
        Some(Path::new(&file.path))
    }

    /// Как читать числа этой колонки.
    pub fn reader_of(&self, column: usize) -> NumberReader {
        let by_cells = || NumberReader::of(self.sheet().cells_of(column));
        self.spec
            .mark
            .map_or_else(by_cells, NumberReader::with_mark)
    }

    /// Числа колонки сверху вниз. `None` — в ячейке не число.
    pub fn numbers_of(&self, column: usize) -> Vec<Option<f64>> {
        let reader = self.reader_of(column);
        let cells = self.sheet().cells_of(column);
        cells.map(|cell| reader.read(cell)).collect()
    }
}

/// Все таблицы проекта. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables(Arc<BTreeMap<TableId, Arc<Table>>>);

impl Tables {
    pub fn get(&self, id: TableId) -> Option<&Table> {
        self.0.get(&id).map(Arc::as_ref)
    }

    /// По порядку появления.
    pub fn iter(&self) -> impl Iterator<Item = &Table> {
        self.0.values().map(Arc::as_ref)
    }

    pub(super) fn put(&mut self, id: TableId, spec: TableSpec) {
        let table = Arc::new(Table { id, spec });
        Arc::make_mut(&mut self.0).insert(id, table);
    }

    /// Меняет таблицу. `None` — такой нет.
    pub(super) fn change<T>(
        &mut self,
        id: TableId,
        change: impl FnOnce(&mut TableSpec) -> T,
    ) -> Option<T> {
        let table = Arc::make_mut(&mut self.0).get_mut(&id)?;
        Some(change(&mut Arc::make_mut(table).spec))
    }

    pub(super) fn remove(&mut self, id: TableId) -> bool {
        self.0.contains_key(&id) && Arc::make_mut(&mut self.0).remove(&id).is_some()
    }
}
