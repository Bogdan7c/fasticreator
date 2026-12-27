//! Настройки диаграммы.
use super::{
    Around, Wire,
    amounts::Pixels,
    field,
    ids::TableRef,
    is_default,
    leads::{is_on, on},
    media::Shade,
    mirror,
    tables::DecimalMark,
    time::Length,
};
use crate::fault::Fault;
use document::model::chart::ChartSpec as ModelSpec;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sheets::{Decimals, Grouping, NumberFormat as ModelFormat, ShortNames};

mirror! {
    enum ChartKind = document::model::chart::ChartKind {
        /// Полосы вправо, имена слева.
        Bars,
        /// Столбцы вверх, имена снизу.
        Columns,
        Line,
        Donut,
    }
}

mirror! {
    #[derive(Copy, Default)]
    enum ChartOrder = document::model::chart::ChartOrder {
        #[default]
        AsInTable,
        LargestFirst,
        SmallestFirst,
    }
}

mirror! {
    /// Что написано у детали.
    #[derive(Copy, Default)]
    enum ChartLabels = document::model::chart::ChartLabels {
        #[default]
        Values,
        /// Доля от всего, проценты.
        Shares,
        Nothing,
    }
}

mirror! {
    /// Как диаграмма вырастает в начале.
    struct Growth = document::model::chart::Growth {
        /// Сколько растёт одна деталь.
        length: Length,
        /// На сколько каждая следующая начинает позже.
        step: Length,
    }
}

mirror! {
    /// Чем красят новые детали. У готовых цвет свой, и новая таблица его не трогает.
    struct ChartInk = document::model::chart::ChartInk {
        axis: Shade,
        /// По порядку: первая полоса, остальные полосы, куски кольца.
        series: Vec<Shade>,
    }
}

/// Как писать числа.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct NumberFormat {
    /// Знак между тройками цифр. Не назван — тройки слитно.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grouping: Option<char>,
    pub mark: DecimalMark,
    /// Сколько знаков после запятой. Не названо — сколько есть у числа.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Как коротко зовут тысячи, миллионы и миллиарды. Не названо — число пишут целиком.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub short: Option<[String; 3]>,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    #[schemars(extend("x-content" = true))]
    pub before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    #[schemars(extend("x-content" = true))]
    pub after: String,
}

impl Wire for NumberFormat {
    type Model = ModelFormat;

    fn read(self, around: &Around<'_>) -> Result<ModelFormat, Fault> {
        Ok(ModelFormat {
            grouping: self.grouping.map_or(Grouping::Nothing, Grouping::By),
            mark: self.mark.read(around)?,
            decimals: self.decimals.map_or(Decimals::AsNeeded, Decimals::Exactly),
            short: self.short.map(ShortNames),
            before: self.before,
            after: self.after,
        })
    }

    fn write(model: &ModelFormat) -> Self {
        let ModelFormat {
            grouping,
            mark,
            decimals,
            short,
            before,
            after,
        } = model;
        Self {
            grouping: match grouping {
                Grouping::Nothing => None,
                Grouping::By(sign) => Some(*sign),
            },
            mark: DecimalMark::write(mark),
            decimals: match decimals {
                Decimals::AsNeeded => None,
                Decimals::Exactly(count) => Some(*count),
            },
            short: short.as_ref().map(|names| names.0.clone()),
            before: before.clone(),
            after: after.clone(),
        }
    }
}

/// Диаграмма: какая, откуда числа и как выглядит.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChartSpec {
    pub kind: ChartKind,
    /// `null` — таблицу убрали, и диаграмма осталась, какой была.
    pub table: Option<TableRef>,
    /// Колонка с именами.
    #[schemars(extend("x-content" = true))]
    pub names: String,
    /// Колонка с числами.
    #[schemars(extend("x-content" = true))]
    pub values: String,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub order: ChartOrder,
    /// Больше деталей не показывать.
    pub most: usize,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub labels: ChartLabels,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub number: NumberFormat,
    pub width: Pixels,
    pub height: Pixels,
    pub thickness: Pixels,
    pub gap: Pixels,
    pub text_size: Pixels,
    /// Считать ли высоту линии от нуля.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub from_zero: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub growth: Option<Growth>,
    pub ink: ChartInk,
}

impl Wire for ChartSpec {
    type Model = ModelSpec;

    fn read(self, around: &Around<'_>) -> Result<ModelSpec, Fault> {
        Ok(ModelSpec {
            kind: self.kind.read(around)?,
            table: field!(around, self.table, "table"),
            names: self.names,
            values: self.values,
            order: self.order.read(around)?,
            most: self.most,
            labels: self.labels.read(around)?,
            number: self.number.read(around)?,
            width: field!(around, self.width, "width"),
            height: field!(around, self.height, "height"),
            thickness: field!(around, self.thickness, "thickness"),
            gap: field!(around, self.gap, "gap"),
            text_size: field!(around, self.text_size, "text_size"),
            from_zero: self.from_zero,
            growth: field!(around, self.growth, "growth"),
            ink: field!(around, self.ink, "ink"),
        })
    }

    fn write(model: &ModelSpec) -> Self {
        let ModelSpec {
            kind,
            table,
            names,
            values,
            order,
            most,
            labels,
            number,
            width,
            height,
            thickness,
            gap,
            text_size,
            from_zero,
            growth,
            ink,
        } = model;
        Self {
            kind: ChartKind::write(kind),
            table: Wire::write(table),
            names: names.clone(),
            values: values.clone(),
            order: ChartOrder::write(order),
            most: *most,
            labels: ChartLabels::write(labels),
            number: NumberFormat::write(number),
            width: Pixels(*width),
            height: Pixels(*height),
            thickness: Pixels(*thickness),
            gap: Pixels(*gap),
            text_size: Pixels(*text_size),
            from_zero: *from_zero,
            growth: Wire::write(growth),
            ink: ChartInk::write(ink),
        }
    }
}
