//! Таблицы проекта и их ячейки.
use super::{Around, Wire, field, mirror};
use crate::fault::Fault;
use document::model::table::TableSpec as ModelSpec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sheets::Sheet as ModelSheet;

mirror! {
    /// Каким знаком отделена дробная часть.
    #[derive(Copy, Default)]
    enum DecimalMark = sheets::DecimalMark {
        #[default]
        Dot,
        Comma,
    }
}

/// Прямоугольная таблица. Имена колонок не повторяются и не бывают пустыми: пустые и лишние поправит сама программа.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    #[schemars(extend("x-content" = true))]
    pub columns: Vec<String>,
    /// Строки ячеек, столько же, сколько колонок.
    #[schemars(extend("x-content" = true))]
    pub rows: Vec<Vec<String>>,
}

impl Wire for Sheet {
    type Model = ModelSheet;

    fn read(self, _: &Around<'_>) -> Result<ModelSheet, Fault> {
        Ok(ModelSheet::new(self.columns, self.rows))
    }

    fn write(model: &ModelSheet) -> Self {
        Self {
            columns: model.columns().to_vec(),
            rows: model.rows().to_vec(),
        }
    }
}

mirror! {
    /// Файл, из которого взята таблица.
    struct TableFile = document::model::table::TableFile {
        #[schemars(extend("x-content" = true, "x-rights" = ["read_files"]))]
        path: String,
        /// Менять ли таблицу вслед за файлом. Пока это так, ячейки руками не правят.
        is_followed: bool,
    }
}

/// Новая таблица.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewTable {
    pub name: String,
    pub sheet: Sheet,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<TableFile>,
    /// Чем отделена дробная часть там, где этого не видно по самим числам.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<DecimalMark>,
}

impl Wire for NewTable {
    type Model = ModelSpec;

    fn read(self, around: &Around<'_>) -> Result<ModelSpec, Fault> {
        Ok(ModelSpec {
            name: self.name,
            sheet: self.sheet.read(around)?,
            file: field!(around, self.file, "file"),
            mark: self.mark.read(around)?,
        })
    }

    fn write(model: &ModelSpec) -> Self {
        let ModelSpec {
            name,
            sheet,
            file,
            mark,
        } = model;
        Self {
            name: name.clone(),
            sheet: Sheet::write(sheet),
            file: Wire::write(file),
            mark: Wire::write(mark),
        }
    }
}
