//! Диаграммы в файле проекта: настройки, нарисованные строки и клипы, в которых живут детали.
use super::numbers::Number;
use super::tables::{DecimalMarkFile, mark_file, mark_of};
use crate::model::{
    chart::{
        Chart, ChartInk, ChartKind, ChartLabels, ChartOrder, ChartRow, ChartSpec, Growth,
        MOST_PARTS, PartRole, Slot,
    },
    ids::{ClipId, TableId},
    repaint::Shade,
    time::Time,
};
use serde::{Deserialize, Serialize};
use sheets::{Decimals, Grouping, NumberFormat, ShortNames};

/// Перечисление файла с теми же вариантами, что и в модели, и переводом в обе стороны.
macro_rules! file_enum {
    ($file:ident, $model:ident { $($variant:ident),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $file { $($variant),* }

        impl $file {
            const fn of(model: $model) -> Self {
                match model { $($model::$variant => Self::$variant),* }
            }

            const fn model(self) -> $model {
                match self { $(Self::$variant => $model::$variant),* }
            }
        }
    };
}

file_enum!(
    ChartKindFile,
    ChartKind {
        Bars,
        Columns,
        Line,
        Donut
    }
);
file_enum!(
    ChartOrderFile,
    ChartOrder {
        AsInTable,
        LargestFirst,
        SmallestFirst
    }
);
file_enum!(
    ChartLabelsFile,
    ChartLabels {
        Values,
        Shares,
        Nothing
    }
);
file_enum!(
    PartRoleFile,
    PartRole {
        Axis,
        Bar,
        Line,
        Slice,
        Dot,
        Name,
        Value
    }
);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NumberFormatFile {
    /// Знак между тройками. Нет — тройки слитно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grouping: Option<char>,
    pub mark: DecimalMarkFile,
    /// Нет — сколько есть у числа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<[String; 3]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub after: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthFile {
    pub length_ticks: i64,
    pub step_ticks: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartRowFile {
    pub name: String,
    pub value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartPartFile {
    pub role: PartRoleFile,
    pub index: usize,
    pub clip: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartFile {
    pub kind: ChartKindFile,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Number>,
    pub names: String,
    pub values: String,
    pub order: ChartOrderFile,
    pub most: usize,
    pub labels: ChartLabelsFile,
    pub number: NumberFormatFile,
    pub width: f32,
    pub height: f32,
    pub thickness: f32,
    pub gap: f32,
    pub text_size: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_zero: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub growth: Option<GrowthFile>,
    /// Цвета новых деталей, по восемь бит на канал.
    pub series: Vec<[u8; 3]>,
    pub axis_color: [u8; 3],
    pub rows: Vec<ChartRowFile>,
    pub parts: Vec<ChartPartFile>,
}

fn number_file(number: &NumberFormat) -> NumberFormatFile {
    NumberFormatFile {
        grouping: match number.grouping {
            Grouping::Nothing => None,
            Grouping::By(sign) => Some(sign),
        },
        mark: mark_file(number.mark),
        decimals: match number.decimals {
            Decimals::AsNeeded => None,
            Decimals::Exactly(count) => Some(count),
        },
        short: number.short.as_ref().map(|names| names.0.clone()),
        before: number.before.clone(),
        after: number.after.clone(),
    }
}

fn number_of(file: &NumberFormatFile) -> NumberFormat {
    NumberFormat {
        grouping: file.grouping.map_or(Grouping::Nothing, Grouping::By),
        mark: mark_of(file.mark),
        decimals: file.decimals.map_or(Decimals::AsNeeded, Decimals::Exactly),
        short: file.short.clone().map(ShortNames),
        before: file.before.clone(),
        after: file.after.clone(),
    }
}

pub(super) fn chart_file(chart: &Chart) -> ChartFile {
    let spec = &chart.spec;
    ChartFile {
        kind: ChartKindFile::of(spec.kind),
        table: spec.table.map(Number::from),
        names: spec.names.clone(),
        values: spec.values.clone(),
        order: ChartOrderFile::of(spec.order),
        most: spec.most,
        labels: ChartLabelsFile::of(spec.labels),
        number: number_file(&spec.number),
        width: spec.width,
        height: spec.height,
        thickness: spec.thickness,
        gap: spec.gap,
        text_size: spec.text_size,
        from_zero: spec.from_zero,
        growth: spec.growth.map(|growth| GrowthFile {
            length_ticks: growth.length.ticks(),
            step_ticks: growth.step.ticks(),
        }),
        series: spec.ink.series.iter().map(|shade| shade.0).collect(),
        axis_color: spec.ink.axis.0,
        rows: chart
            .rows
            .iter()
            .map(|row| ChartRowFile {
                name: row.name.clone(),
                value: row.value,
            })
            .collect(),
        parts: chart
            .clips
            .iter()
            .map(|(slot, clip)| ChartPartFile {
                role: PartRoleFile::of(slot.role),
                index: slot.index,
                clip: clip.into(),
            })
            .collect(),
    }
}

pub(super) fn chart_of(file: &ChartFile) -> Chart {
    let spec = ChartSpec {
        kind: file.kind.model(),
        table: file.table.map(TableId::from),
        names: file.names.clone(),
        values: file.values.clone(),
        order: file.order.model(),
        most: file.most,
        labels: file.labels.model(),
        number: number_of(&file.number),
        width: file.width,
        height: file.height,
        thickness: file.thickness,
        gap: file.gap,
        text_size: file.text_size,
        from_zero: file.from_zero,
        growth: file.growth.map(|growth| Growth {
            length: Time::from_ticks(growth.length_ticks),
            step: Time::from_ticks(growth.step_ticks),
        }),
        ink: ChartInk {
            axis: Shade(file.axis_color),
            series: file.series.iter().copied().map(Shade).collect(),
        },
    };
    Chart {
        // Нелепые числа из файла, исправленного руками, модель приводит к своим пределам.
        spec: spec.within_limits(),
        rows: file
            .rows
            .iter()
            .filter(|row| row.value.is_finite())
            .take(MOST_PARTS)
            .map(|row| ChartRow {
                name: row.name.clone(),
                value: row.value,
            })
            .collect(),
        clips: file
            .parts
            .iter()
            .map(|part| {
                let role = part.role.model();
                let slot = Slot {
                    role,
                    index: part.index,
                };
                (slot, ClipId::from(part.clip))
            })
            .collect(),
    }
}
