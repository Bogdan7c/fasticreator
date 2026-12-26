//! Таблицы: значения, которым мало нескольких чисел.
//!
//! Они лежат в конце буфера параметров, а в `Params` приходит только место начала. Сама таблица в
//! `Params` копировалась бы на каждую точку картинки.
use std::sync::Arc;

/// Что за таблица. Шейдер различает их по имени поля структуры из `tables.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::render) enum TableKind {
    Curve,
    Gradient,
    Grid,
}

impl TableKind {
    /// Поле с местом начала.
    pub(super) const fn field(self) -> &'static str {
        match self {
            Self::Curve => "curve",
            Self::Gradient => "gradient",
            Self::Grid => "grid",
        }
    }

    pub(super) fn of_field(name: &str) -> Option<Self> {
        let all = [Self::Curve, Self::Gradient, Self::Grid];
        all.into_iter().find(|kind| kind.field() == name)
    }

    /// Тип поля `Params`, как его пишет автор эффекта.
    pub(in crate::render) const fn type_name(self) -> &'static str {
        match self {
            Self::Curve => "Curve",
            Self::Gradient => "Gradient",
            Self::Grid => "Grid",
        }
    }
}

/// Готовая таблица. Копия дешёвая: строки общие.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::render) struct Table {
    pub(super) kind: TableKind,
    pub(super) rows: Arc<[[f32; 4]]>,
}

impl Table {
    pub(in crate::render) fn new(
        kind: TableKind,
        rows: impl IntoIterator<Item = [f32; 4]>,
    ) -> Self {
        Self {
            kind,
            rows: rows.into_iter().collect(),
        }
    }

    pub(in crate::render) fn rows(&self) -> &[[f32; 4]] {
        &self.rows
    }
}
