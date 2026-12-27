//! Диаграмма: графика, у которой длины, места и надписи берутся из таблицы.
//!
//! Внутри лежат обычные фигуры и титры, их открывают и правят. Из таблицы приходит только то, что она знает:
//! сколько деталей, какой они длины и что на них написано. Цвета, шрифты и эффекты принадлежат человеку.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `rows` | Какие строки таблицы попадут на диаграмму |
//! | `plan` | Где стоит каждая деталь и какой она длины |
mod plan;
mod rows;

pub(in crate::model) use plan::HOLE;
pub use plan::{Grown, PartContent, PartRole, PlannedPart, Slot, plan};
pub use rows::{ChartRow, chart_rows, skipped_rows, usual_columns};

use crate::model::inherit::inherits;
use crate::model::weight::weighs;
use crate::model::{
    ids::{ClipId, TableId},
    repaint::Shade,
    settings::FrameSize,
    table::Table,
    time::{TICKS_PER_SECOND, Time},
};
use sheets::{Decimals, NumberFormat};
use std::{collections::BTreeMap, ops::RangeInclusive};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChartKind {
    /// Полосы вправо, имена слева.
    Bars,
    /// Столбцы вверх, имена снизу.
    Columns,
    Line,
    Donut,
}

impl ChartKind {
    pub const ALL: [Self; 4] = [Self::Bars, Self::Columns, Self::Line, Self::Donut];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Bars => "Bars",
            Self::Columns => "Columns",
            Self::Line => "Line",
            Self::Donut => "Donut",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChartOrder {
    #[default]
    AsInTable,
    LargestFirst,
    SmallestFirst,
}

/// Что написано у детали.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChartLabels {
    #[default]
    Values,
    /// Доля от всего, проценты.
    Shares,
    Nothing,
}

/// Как диаграмма вырастает в начале.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Growth {
    /// Сколько растёт одна деталь.
    pub length: Time,
    /// На сколько каждая следующая начинает позже.
    pub step: Time,
}

/// Чем красят новые детали. У готовых цвет свой, и новая таблица его не трогает.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChartInk {
    pub axis: Shade,
    /// По порядку: первая полоса, остальные полосы, куски кольца.
    pub series: Vec<Shade>,
}

impl ChartInk {
    /// Цвета кончились — идут по кругу.
    pub fn of(&self, index: usize) -> Shade {
        let shade = self.series.get(index % self.series.len().max(1));
        shade.copied().unwrap_or(self.axis)
    }
}

/// Настройки диаграммы. Размеры — в точках кадра.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    pub kind: ChartKind,
    /// `None` — таблицу убрали, и диаграмма осталась, какой была.
    pub table: Option<TableId>,
    /// Колонки по именам: в файле их могут переставить.
    pub names: String,
    pub values: String,
    pub order: ChartOrder,
    /// Больше деталей не показывать.
    pub most: usize,
    pub labels: ChartLabels,
    pub number: NumberFormat,
    pub width: f32,
    pub height: f32,
    pub thickness: f32,
    pub gap: f32,
    pub text_size: f32,
    /// Считать ли высоту линии от нуля. У полос и столбцов ноль всегда на месте: иначе они врали бы.
    pub from_zero: bool,
    pub growth: Option<Growth>,
    pub ink: ChartInk,
}

inherits!(ChartSpec { kind, table, names, values, order, most, labels, number, width, height, thickness, gap, text_size, from_zero, growth, ink; });

/// Деталей больше не бывает: дальше диаграмму не прочесть, а монтаж из тысяч клипов тормозил бы.
pub const MOST_PARTS: usize = 200;

/// Пределы размеров, точки кадра. Дальше них настройка теряет смысл, а нечисло сломало бы раскладку.
pub const SIZE_LIMITS: RangeInclusive<f32> = 1.0..=20_000.0;
pub const TEXT_LIMITS: RangeInclusive<f32> = 4.0..=2_000.0;
pub const GAP_LIMITS: RangeInclusive<f32> = 0.0..=2_000.0;
/// Длиннее минуты появление не бывает.
const MOST_GROWTH: Time = Time::from_ticks(TICKS_PER_SECOND * 60);

impl ChartSpec {
    /// Отличаются ли настройки `other` только словами вокруг числа: их набирают по букве.
    pub fn is_retyped_as(&self, other: &Self) -> bool {
        let mut same = self.clone();
        same.number.before.clone_from(&other.number.before);
        same.number.after.clone_from(&other.number.after);
        self != other && same == *other
    }

    /// Берёт числа из этой таблицы: колонки угадывает по содержимому, а дробную часть пишет так же.
    pub fn reading(mut self, table: &Table) -> Self {
        let (names, values) = usual_columns(table);
        self.table = Some(table.id());
        (self.names, self.values) = (names, values);
        if let Some(mark) = table.mark() {
            self.number.mark = mark;
        }
        self
    }

    /// Та же диаграмма другого вида. Размеры и порядок, которых не меняли, становятся такими, какие этому виду
    /// идут; изменённые остаются.
    pub fn turned_into(mut self, kind: ChartKind, frame: FrameSize) -> Self {
        let was = Self::fitting(self.kind, frame, ChartInk::default());
        let now = Self::fitting(kind, frame, ChartInk::default());
        fn follow<T: PartialEq>(own: &mut T, was: &T, now: T) {
            if own == was {
                *own = now;
            }
        }
        follow(&mut self.thickness, &was.thickness, now.thickness);
        follow(&mut self.gap, &was.gap, now.gap);
        follow(&mut self.order, &was.order, now.order);
        follow(&mut self.labels, &was.labels, now.labels);
        follow(&mut self.most, &was.most, now.most);
        self.kind = kind;
        self
    }

    /// Те же настройки, где каждое число в своих пределах.
    pub fn within_limits(mut self) -> Self {
        let kept = |value: f32, limits: RangeInclusive<f32>| {
            let least = *limits.start();
            if value.is_finite() {
                value.clamp(least, *limits.end())
            } else {
                least
            }
        };
        self.width = kept(self.width, SIZE_LIMITS);
        self.height = kept(self.height, SIZE_LIMITS);
        self.thickness = kept(self.thickness, SIZE_LIMITS);
        self.gap = kept(self.gap, GAP_LIMITS);
        self.text_size = kept(self.text_size, TEXT_LIMITS);
        self.most = self.most.clamp(1, MOST_PARTS);
        self.growth = self.growth.map(|growth| Growth {
            // Нулевой рост поставил бы два ключа в одно место.
            length: growth.length.clamp(Time::from_ticks(1), MOST_GROWTH),
            step: growth.step.clamp(Time::ZERO, MOST_GROWTH),
        });
        self
    }

    /// Новая диаграмма на глаз для кадра этого размера.
    pub fn fitting(kind: ChartKind, frame: FrameSize, ink: ChartInk) -> Self {
        /// Высота кадра, под которую подобраны размеры.
        const USUAL_FRAME: f32 = 1080.0;
        let (across, down) = (frame.width() as f32, frame.height() as f32);
        let ratio = across.min(down) / USUAL_FRAME;
        let is_donut = kind == ChartKind::Donut;
        // Под столбцом стоит его имя, поэтому он шире полосы.
        let (thickness, gap) = if kind == ChartKind::Columns {
            (150.0, 70.0)
        } else {
            (56.0, 26.0)
        };
        Self {
            kind,
            table: None,
            names: String::new(),
            values: String::new(),
            order: if is_donut {
                ChartOrder::LargestFirst
            } else {
                ChartOrder::AsInTable
            },
            most: match kind {
                ChartKind::Line => 60,
                ChartKind::Donut => 8,
                ChartKind::Bars | ChartKind::Columns => 12,
            },
            labels: if is_donut {
                ChartLabels::Shares
            } else {
                ChartLabels::Values
            },
            number: NumberFormat {
                decimals: Decimals::AsNeeded,
                ..NumberFormat::default()
            },
            width: (1400.0 * ratio).min(across * 0.85).round(),
            height: (640.0 * ratio).min(down * 0.7).round(),
            thickness: (thickness * ratio).round(),
            gap: (gap * ratio).round(),
            text_size: (36.0 * ratio).round(),
            from_zero: false,
            growth: Some(Growth {
                length: Time::from_ticks(TICKS_PER_SECOND * 4 / 5),
                step: Time::from_ticks(TICKS_PER_SECOND / 10),
            }),
            ink,
        }
    }
}

/// Диаграмма вместе с клипами, в которых живут её детали.
#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub spec: ChartSpec,
    /// Строки, которые нарисованы сейчас. Из таблицы они могли уже уйти.
    pub rows: Vec<ChartRow>,
    /// Деталь → клип внутри графики.
    pub clips: BTreeMap<Slot, ClipId>,
}

weighs!(Chart {
    heap: [spec, rows],
    lists: [clips],
    plain: [],
    shared: [],
});
weighs!(ChartSpec {
    heap: [names, values, number, ink],
    lists: [],
    plain: [
        kind, table, order, most, labels, width, height, thickness, gap, text_size, from_zero,
        growth
    ],
    shared: [],
});

weighs!(ChartInk {
    heap: [],
    lists: [series],
    plain: [axis],
    shared: [],
});
