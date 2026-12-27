//! Таблицы проекта. Ячейки пишутся целиком: диаграммы живут и без файла, из которого они пришли.
use super::LoadError;
use super::numbers::Number;
use crate::model::{
    ids::TableId,
    table::{Table, TableFile, TableSpec},
};
use serde::{Deserialize, Serialize};
use sheets::{DecimalMark, Sheet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableEntryFile {
    pub id: Number,
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<TableSourceFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_mark: Option<DecimalMarkFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableSourceFile {
    pub path: String,
    pub follows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecimalMarkFile {
    Dot,
    Comma,
}

pub(super) const fn mark_file(mark: DecimalMark) -> DecimalMarkFile {
    match mark {
        DecimalMark::Dot => DecimalMarkFile::Dot,
        DecimalMark::Comma => DecimalMarkFile::Comma,
    }
}

pub(super) const fn mark_of(file: DecimalMarkFile) -> DecimalMark {
    match file {
        DecimalMarkFile::Dot => DecimalMark::Dot,
        DecimalMarkFile::Comma => DecimalMark::Comma,
    }
}

pub(super) fn table_file(table: &Table) -> TableEntryFile {
    TableEntryFile {
        id: table.id().into(),
        name: table.name().to_owned(),
        columns: table.sheet().columns().to_vec(),
        rows: table.sheet().rows().to_vec(),
        file: table.file().map(|file| TableSourceFile {
            path: file.path.clone(),
            follows: file.is_followed,
        }),
        decimal_mark: table.mark().map(mark_file),
    }
}

pub(super) fn table_of(file: &TableEntryFile) -> Result<(TableId, TableSpec), LoadError> {
    let sheet = Sheet::new(file.columns.clone(), file.rows.clone());
    // Имена и пределы таблица чинит сама. Раз пришлось чинить, в файл лазили руками и ошиблись.
    if sheet.columns() != file.columns || sheet.rows() != file.rows {
        return Err(LoadError::BrokenTable);
    }
    let spec = TableSpec {
        name: file.name.clone(),
        sheet,
        file: file.file.as_ref().map(|source| TableFile {
            path: source.path.clone(),
            is_followed: source.follows,
        }),
        mark: file.decimal_mark.map(mark_of),
    };
    Ok((TableId::from(file.id), spec))
}
