//! Таблицы проекта: по ним рисуют диаграммы и делают по клипу или по ролику на строку.
//!
//! Ячейки живут в самом проекте. Файл рядом нужен, только чтобы следить за его правками: потеряется файл —
//! диаграммы останутся.
use crate::model::difference::{Compare, DocumentObject, Property, compares};
use crate::model::ids::TableId;
use crate::model::inherit::{Inherit, Way, pick_each};
use crate::model::wanted::{Picked, Wanted};
use crate::model::weight::{Weight, weighs, whole};
use sheets::{DecimalMark, NumberReader, Reading, Sheet};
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
    /// Чем отделена дробная часть там, где этого не видно по самим числам колонки. `None` — человек ещё не
    /// сказал.
    pub mark: Option<DecimalMark>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    id: TableId,
    spec: TableSpec,
    /// Прочитанные числа, по колонкам. Их спрашивают каждый кадр и диаграммы, и окно, а таблица бывает
    /// большой: читается она один раз на правку.
    readings: Vec<Vec<Reading>>,
}

compares!(TableSpec { name, sheet, file, mark; });

impl Compare for Table {
    const FIELDS: &'static [&'static str] = TableSpec::FIELDS;

    fn changed_since(&self, before: &Self) -> Vec<Property> {
        // Прочитанные числа считаются по самим ячейкам.
        self.spec.changed_since(&before.spec)
    }

    fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        self.spec.take(&now.spec, wanted);
        self.read_again();
    }
}

impl Table {
    pub(super) const fn spec(&self) -> &TableSpec {
        &self.spec
    }

    fn new(id: TableId, spec: TableSpec) -> Self {
        let mut table = Self {
            id,
            spec,
            readings: Vec::new(),
        };
        table.read_again();
        table
    }

    fn read_again(&mut self) {
        let (sheet, mark) = (&self.spec.sheet, self.spec.mark);
        let columns = (0..sheet.columns().len()).map(|column| {
            let reader = NumberReader::of(sheet.cells_of(column)).or_mark(mark);
            sheet
                .cells_of(column)
                .map(|cell| reader.look(cell))
                .collect()
        });
        self.readings = columns.collect();
    }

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

    /// Что за число в ячейке.
    pub fn reading(&self, row: usize, column: usize) -> Reading {
        let cells = self.readings.get(column);
        let reading = cells.and_then(|cells| cells.get(row));
        reading.copied().unwrap_or(Reading::Nothing)
    }

    /// Ячейки колонки сверху вниз, прочитанные как числа.
    pub fn readings_of(&self, column: usize) -> &[Reading] {
        self.readings.get(column).map_or(&[], Vec::as_slice)
    }

    /// Ячейки, которые можно понять двояко: строка и колонка. Пока человек не сказал, что значит запятая,
    /// такие числа не берутся никуда.
    pub fn two_ways(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let columns = self.readings.iter().enumerate();
        columns.flat_map(|(column, cells)| {
            let cells = cells.iter().enumerate();
            let unclear = cells.filter(|(_, reading)| matches!(reading, Reading::TwoWays { .. }));
            unclear.map(move |(row, _)| (row, column))
        })
    }
}

impl Weight for Table {
    fn heap(&self) -> usize {
        let readings = self.readings.iter().map(|column| size_of_val(&**column));
        self.spec.heap() + readings.sum::<usize>()
    }
}

impl Weight for TableSpec {
    fn heap(&self) -> usize {
        let columns = self.sheet.columns().iter().map(whole);
        let cells = self.sheet.rows().iter().flatten().map(whole);
        self.name.heap() + self.file.heap() + columns.chain(cells).sum::<usize>()
    }
}

weighs!(TableFile {
    heap: [path],
    lists: [],
    plain: [is_followed],
    shared: [],
});

/// Все таблицы проекта. Копия дешёвая: история правок хранит документ целиком.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables(Arc<BTreeMap<TableId, Arc<Table>>>);

impl Inherit for Tables {
    fn inherited(&self, then: &Self, now: &Self, _: Way) -> Self {
        if self.is_same(then) {
            return now.clone();
        }
        Self(Arc::new(pick_each(&self.0, &then.0, &now.0)))
    }
}

impl Tables {
    /// Одна ли это память: ответ стоит сравнения указателей.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Берёт у `now` выбранное: таблицы, каждую целиком.
    pub(crate) fn take(&mut self, now: &Self, picked: Picked<'_>) {
        if !self.is_same(now) {
            let own = Arc::make_mut(&mut self.0);
            picked.whole(own, &now.0, DocumentObject::Table);
        }
    }

    /// Байты таблиц, которых у `other` нет.
    pub(crate) fn weight_apart(&self, other: &Self) -> usize {
        let own = self.0.iter().filter(|(id, table)| {
            let known = other.0.get(id);
            !known.is_some_and(|known| Arc::ptr_eq(known, table))
        });
        own.map(|(_, table)| whole(&**table)).sum()
    }

    pub fn get(&self, id: TableId) -> Option<&Table> {
        self.0.get(&id).map(Arc::as_ref)
    }

    /// По порядку появления.
    pub fn iter(&self) -> impl Iterator<Item = &Table> {
        self.0.values().map(Arc::as_ref)
    }

    pub(super) fn put(&mut self, id: TableId, spec: TableSpec) {
        let table = Arc::new(Table::new(id, spec));
        Arc::make_mut(&mut self.0).insert(id, table);
    }

    /// Меняет таблицу. `None` — такой нет.
    pub(super) fn change<T>(
        &mut self,
        id: TableId,
        change: impl FnOnce(&mut TableSpec) -> T,
    ) -> Option<T> {
        let table = Arc::make_mut(&mut self.0).get_mut(&id)?;
        let table = Arc::make_mut(table);
        let answer = change(&mut table.spec);
        table.read_again();
        Some(answer)
    }

    pub(super) fn remove(&mut self, id: TableId) -> bool {
        self.0.contains_key(&id) && Arc::make_mut(&mut self.0).remove(&id).is_some()
    }
}
