//! Где стоит каждая деталь диаграммы. Места — от её середины, ось Y вниз.
use super::{ChartKind, ChartLabels, ChartRow, ChartSpec};
use crate::model::{beside::Side, mask::MaskVector, pivot::PivotSpot, time::Time};
use sheets::{Decimals, NumberFormat};

/// Что это за деталь. Порядок — снизу вверх, как они лежат друг на друге.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartRole {
    /// Черта, от которой растут полосы.
    Axis,
    Bar,
    Line,
    Slice,
    /// Точка линии или цвет в списке у кольца.
    Dot,
    Name,
    Value,
}

impl PartRole {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Axis => "Axis",
            Self::Bar => "Bar",
            Self::Line => "Line",
            Self::Slice => "Slice",
            Self::Dot => "Dot",
            Self::Name => "Name",
            Self::Value => "Value",
        }
    }
}

/// Деталь по месту в ряду, а не по имени строки: первая полоса остаётся первой, какая бы строка в неё ни
/// попала, и её цвет вместе с ней.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot {
    pub role: PartRole,
    pub index: usize,
}

impl Slot {
    const fn new(role: PartRole, index: usize) -> Self {
        Self { role, index }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PartContent {
    Box {
        width: f32,
        height: f32,
    },
    /// Кусок кольца: углы в градусах от верха по часовой стрелке.
    Slice {
        size: f32,
        start: f32,
        sweep: f32,
    },
    Dot {
        size: f32,
    },
    Path(Vec<MaskVector>),
    Words {
        text: String,
        size: f32,
        /// Какой точкой текст стоит на своём месте.
        hold: PivotSpot,
        /// Шире строка не бывает: дальше буквы ужимаются.
        longest: f32,
    },
}

/// Что растёт у детали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grown {
    Width,
    Height,
    /// Угол куска и его начало.
    Fan,
    /// Линия рисуется.
    Draw,
    /// Число бежит.
    Count,
    /// Деталь проявляется.
    Appear,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedPart {
    pub slot: Slot,
    pub place: MaskVector,
    pub content: PartContent,
    /// За кем стоит: полоса растёт, и подпись едет за её краем.
    pub beside: Option<(Slot, Side, f32)>,
    pub grows: Option<(Grown, Time, Time)>,
}

/// Доля ширины диаграммы, которую могут занять имена и числа.
const MOST_NAMES: f32 = 0.38;
const MOST_VALUES: f32 = 0.3;
/// Отступ подписи от детали, доли размера букв.
const LABEL_GAP: f32 = 0.55;
/// Дыра кольца у нового куска, проценты.
pub(in crate::model) const HOLE: f32 = 58.0;
/// Сколько места по высоте остаётся над верхней точкой линии и под нижней.
const LINE_MARGIN: f32 = 0.08;

/// `measure` — ширина надписи обычным шрифтом диаграммы.
pub fn plan(
    spec: &ChartSpec,
    rows: &[ChartRow],
    measure: &impl Fn(&str) -> f32,
) -> Vec<PlannedPart> {
    if rows.is_empty() {
        return Vec::new();
    }
    let labels = labels(spec, rows);
    let bench = Bench {
        spec,
        rows,
        labels: &labels,
        measure,
    };
    match spec.kind {
        ChartKind::Bars => bench.bars(),
        ChartKind::Columns => bench.columns(),
        ChartKind::Line => bench.line(),
        ChartKind::Donut => bench.donut(),
    }
}

/// Надписи у деталей. Пустая — надписи нет.
fn labels(spec: &ChartSpec, rows: &[ChartRow]) -> Vec<String> {
    let whole: f64 = rows.iter().map(|row| row.value.abs()).sum();
    let share = NumberFormat {
        decimals: Decimals::Exactly(0),
        after: "%".to_owned(),
        ..NumberFormat::default()
    };
    let rows = rows.iter().map(|row| match spec.labels {
        ChartLabels::Values => spec.number.show(row.value),
        ChartLabels::Shares if whole > 0.0 => share.show(row.value / whole * 100.0),
        ChartLabels::Shares | ChartLabels::Nothing => String::new(),
    });
    rows.collect()
}

struct Bench<'a, M> {
    spec: &'a ChartSpec,
    rows: &'a [ChartRow],
    labels: &'a [String],
    measure: &'a M,
}

/// Отрезок, на котором лежат все значения вместе с нулём.
struct Scale {
    least: f64,
    span: f64,
}

impl Scale {
    fn of(rows: &[ChartRow]) -> Self {
        let values = rows.iter().map(|row| row.value);
        let (least, most) = values.fold((0.0_f64, 0.0_f64), |(least, most), value| {
            (least.min(value), most.max(value))
        });
        Self {
            least,
            // Одни нули: длина у всех нулевая, а не бесконечная.
            span: if most > least { most - least } else { 1.0 },
        }
    }

    fn length(&self, value: f64, room: f32) -> f32 {
        (value.abs() / self.span * f64::from(room)) as f32
    }
}

impl<M: Fn(&str) -> f32> Bench<'_, M> {
    fn label_gap(&self) -> f32 {
        (self.spec.text_size * LABEL_GAP).round()
    }

    fn widest<'t>(&self, texts: impl Iterator<Item = &'t str>, most: f32) -> f32 {
        let widths = texts.map(|text| (self.measure)(text));
        widths.fold(0.0, f32::max).min(most)
    }

    /// Когда растёт деталь с этим номером.
    fn turn(&self, grown: Grown, index: usize) -> Option<(Grown, Time, Time)> {
        let growth = self.spec.growth?;
        let index = i64::try_from(index).ok()?;
        let start = growth.step.ticks().saturating_mul(index);
        let end = start.saturating_add(growth.length.ticks());
        Some((grown, Time::from_ticks(start), Time::from_ticks(end)))
    }

    /// Толщина и просвет полос: если вместе они не помещаются в `room`, ужимаются одинаково.
    fn pitch(&self, room: f32) -> (f32, f32, f32) {
        let count = self.rows.len() as f32;
        let wanted = self.spec.thickness * count + self.spec.gap * (count - 1.0);
        let share = if wanted > room { room / wanted } else { 1.0 };
        (
            self.spec.thickness * share,
            self.spec.gap * share,
            wanted * share,
        )
    }

    fn words(
        &self,
        slot: Slot,
        text: &str,
        place: MaskVector,
        hold: PivotSpot,
        longest: f32,
    ) -> Option<PlannedPart> {
        (!text.trim().is_empty()).then(|| PlannedPart {
            slot,
            place,
            content: PartContent::Words {
                text: text.to_owned(),
                size: self.spec.text_size,
                hold,
                longest,
            },
            beside: None,
            grows: None,
        })
    }

    fn bars(&self) -> Vec<PlannedPart> {
        let (width, gap) = (self.spec.width, self.label_gap());
        let names = self.rows.iter().map(|row| row.name.as_str());
        let names = self.widest(names, width * MOST_NAMES);
        let values = self.widest(self.labels.iter().map(String::as_str), width * MOST_VALUES);
        let scale = Scale::of(self.rows);
        let beside = |label: f32| if label > 0.0 { label + gap } else { 0.0 };
        // Подпись отрицательной полосы стоит слева от неё.
        let below_zero = if scale.least < 0.0 {
            beside(values)
        } else {
            0.0
        };
        let left = -width / 2.0 + beside(names) + below_zero;
        let room = (width / 2.0 - beside(values) - left).max(1.0);
        let zero = left + scale.length(scale.least, room);
        let (thick, between, whole) = self.pitch(self.spec.height);
        let axis = Slot::new(PartRole::Axis, 0);
        let mut parts = vec![
            self.axis(MaskVector::new(zero, 0.0), |thin| PartContent::Box {
                width: thin,
                height: whole + between.max(thick / 2.0),
            }),
        ];
        for (index, row) in self.rows.iter().enumerate() {
            let middle = -whole / 2.0 + thick / 2.0 + index as f32 * (thick + between);
            let is_below = row.value < 0.0;
            let (side, way, hold) = if is_below {
                (Side::LeftOf, -1.0, PivotSpot::RIGHT)
            } else {
                (Side::RightOf, 1.0, PivotSpot::LEFT)
            };
            let length = scale.length(row.value, room);
            let bar = Slot::new(PartRole::Bar, index);
            parts.push(PlannedPart {
                slot: bar,
                place: MaskVector::new(zero + way * length / 2.0, middle),
                content: PartContent::Box {
                    width: length,
                    height: thick,
                },
                beside: Some((axis, side, 0.0)),
                grows: self.turn(Grown::Width, index),
            });
            let name = MaskVector::new(left - below_zero - gap, middle);
            let slot = Slot::new(PartRole::Name, index);
            parts.extend(self.words(slot, &row.name, name, PivotSpot::RIGHT, names));
            let value = MaskVector::new(zero + way * (length + gap), middle);
            let slot = Slot::new(PartRole::Value, index);
            let value = self.words(slot, &self.labels[index], value, hold, values);
            parts.extend(value.map(|part| PlannedPart {
                beside: Some((bar, side, gap)),
                grows: self.turn(Grown::Count, index),
                ..part
            }));
        }
        parts
    }

    fn columns(&self) -> Vec<PlannedPart> {
        let gap = self.label_gap();
        let line = self.spec.text_size * 1.3;
        let (thick, between, whole) = self.pitch(self.spec.width);
        let scale = Scale::of(self.rows);
        let has_values = self.labels.iter().any(|label| !label.is_empty());
        let label = if has_values { line + gap / 2.0 } else { 0.0 };
        let below_zero = if scale.least < 0.0 { label } else { 0.0 };
        let top = -self.spec.height / 2.0 + label;
        let bottom = self.spec.height / 2.0 - line - gap - below_zero;
        let room = (bottom - top).max(1.0);
        let zero = bottom - scale.length(scale.least, room);
        let axis = Slot::new(PartRole::Axis, 0);
        let mut parts = vec![
            self.axis(MaskVector::new(0.0, zero), |thin| PartContent::Box {
                width: whole + between.max(thick / 2.0),
                height: thin,
            }),
        ];
        // Подписи соседей не должны налезать друг на друга.
        let longest = (thick + between) * 0.95;
        for (index, row) in self.rows.iter().enumerate() {
            let middle = -whole / 2.0 + thick / 2.0 + index as f32 * (thick + between);
            let (side, way) = if row.value < 0.0 {
                (Side::Below, 1.0)
            } else {
                (Side::Above, -1.0)
            };
            let length = scale.length(row.value, room);
            let column = Slot::new(PartRole::Bar, index);
            parts.push(PlannedPart {
                slot: column,
                place: MaskVector::new(middle, zero + way * length / 2.0),
                content: PartContent::Box {
                    width: thick,
                    height: length,
                },
                beside: Some((axis, side, 0.0)),
                grows: self.turn(Grown::Height, index),
            });
            let under = self.spec.height / 2.0 - line / 2.0;
            let name = MaskVector::new(middle, under);
            let slot = Slot::new(PartRole::Name, index);
            parts.extend(self.words(slot, &row.name, name, PivotSpot::CENTER, longest));
            let value = MaskVector::new(middle, zero + way * (length + label / 2.0));
            let slot = Slot::new(PartRole::Value, index);
            let value = self.words(slot, &self.labels[index], value, PivotSpot::CENTER, longest);
            parts.extend(value.map(|part| PlannedPart {
                beside: Some((column, side, gap / 2.0)),
                grows: self.turn(Grown::Count, index),
                ..part
            }));
        }
        parts
    }

    fn axis(&self, place: MaskVector, content: impl FnOnce(f32) -> PartContent) -> PlannedPart {
        // Тоньше двух точек черта мерцала бы при движении.
        let thin = (self.spec.text_size / 14.0).round().max(2.0);
        PlannedPart {
            slot: Slot::new(PartRole::Axis, 0),
            place,
            content: content(thin),
            beside: None,
            grows: None,
        }
    }

    fn line(&self) -> Vec<PlannedPart> {
        let line = self.spec.text_size * 1.3;
        let values = self.rows.iter().map(|row| row.value);
        let (least, most) = values.fold((f64::MAX, f64::MIN), |(least, most), value| {
            (least.min(value), most.max(value))
        });
        let least = if self.spec.from_zero {
            least.min(0.0)
        } else {
            least
        };
        let span = if most > least { most - least } else { 1.0 };
        let has_values = self.labels.iter().any(|label| !label.is_empty());
        let top = -self.spec.height / 2.0 + if has_values { line } else { 0.0 };
        let bottom = self.spec.height / 2.0 - line * 1.5;
        let margin = (bottom - top).max(1.0) * LINE_MARGIN;
        // Под нижней точкой стоит её число: ему нужна целая строка до черты.
        let floor = bottom
            - if has_values {
                margin.max(line * 1.4)
            } else {
                margin
            };
        let room = f64::from((floor - top - margin).max(1.0));
        let step = self.spec.width / (self.rows.len().max(2) - 1) as f32;
        let points: Vec<MaskVector> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let up = (row.value - least) / span * room;
                MaskVector::new(
                    -self.spec.width / 2.0 + step * index as f32,
                    (f64::from(floor) - up) as f32,
                )
            })
            .collect();
        let mut parts = vec![
            self.axis(MaskVector::new(0.0, bottom), |thin| PartContent::Box {
                width: self.spec.width,
                height: thin,
            }),
        ];
        // Из одной точки линии не выйдет: остаётся сама точка с подписью.
        if points.len() > 1 {
            parts.push(PlannedPart {
                slot: Slot::new(PartRole::Line, 0),
                place: MaskVector::ZERO,
                content: PartContent::Path(points.clone()),
                beside: None,
                grows: self.turn(Grown::Draw, 0),
            });
        }
        let ways = way_shares(&points);
        let values = self.widest(self.labels.iter().map(String::as_str), f32::MAX);
        let names = self.rows.iter().map(|row| row.name.as_str());
        let names = self.widest(names, step * 4.0);
        let every = |width: f32| (width * 1.15 / step).ceil().max(1.0) as usize;
        let last = self.rows.len() - 1;
        for (index, point) in points.iter().enumerate() {
            let appear = self.appear(ways[index]);
            parts.push(PlannedPart {
                slot: Slot::new(PartRole::Dot, index),
                place: *point,
                content: PartContent::Dot {
                    size: (self.spec.text_size * 0.5).round(),
                },
                beside: None,
                grows: appear,
            });
            let name = MaskVector::new(point.x, bottom + line);
            let slot = Slot::new(PartRole::Name, index);
            // Подписи, которым тесно, стоят через одну: крайняя правая есть всегда.
            if (last - index).is_multiple_of(every(names)) {
                let name = self.words(
                    slot,
                    &self.rows[index].name,
                    name,
                    PivotSpot::CENTER,
                    step * every(names) as f32,
                );
                parts.extend(name);
            }
            if (last - index).is_multiple_of(every(values)) {
                // Во впадине число стоит под точкой: над ней его перечеркнула бы сама линия.
                let way = if is_hollow(&points, index) { 1.0 } else { -1.0 };
                let place = MaskVector::new(point.x, point.y + way * line * 0.8);
                let slot = Slot::new(PartRole::Value, index);
                let longest = step * every(values) as f32;
                let label = &self.labels[index];
                let value = self.words(slot, label, place, PivotSpot::CENTER, longest);
                parts.extend(value.map(|part| PlannedPart {
                    grows: appear,
                    ..part
                }));
            }
        }
        parts
    }

    /// Точка линии проявляется, когда до неё дошло перо.
    fn appear(&self, share: f32) -> Option<(Grown, Time, Time)> {
        const BLINK: f64 = 0.15;
        let whole = self.spec.growth?.length.ticks() as f64;
        let start = whole * f64::from(share) * (1.0 - BLINK);
        let ticks = |at: f64| Time::from_ticks(at as i64);
        Some((Grown::Appear, ticks(start), ticks(start + whole * BLINK)))
    }

    fn donut(&self) -> Vec<PlannedPart> {
        let gap = self.label_gap();
        let size = self.spec.height.min(self.spec.width / 2.0);
        let dot = (self.spec.text_size * 0.6).round();
        let names = self.rows.iter().map(|row| row.name.as_str());
        let names = self.widest(names, self.spec.width * MOST_NAMES);
        let values = self.widest(
            self.labels.iter().map(String::as_str),
            self.spec.width * MOST_VALUES,
        );
        // Кольцо и список вместе стоят посередине.
        let list = dot
            + gap
            + names
            + if values > 0.0 {
                gap * 2.0 + values
            } else {
                0.0
            };
        let apart = size * 0.14;
        let left = -(size + apart + list) / 2.0;
        let ring = MaskVector::new(left + size / 2.0, 0.0);
        let dots = left + size + apart + dot / 2.0;
        let whole: f64 = self.rows.iter().map(|row| row.value).sum();
        let step = (self.spec.text_size * 1.7).min(self.spec.height / self.rows.len() as f32);
        let mut turned = 0.0;
        let mut parts = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let sweep = row.value / whole * 360.0;
            parts.push(PlannedPart {
                slot: Slot::new(PartRole::Slice, index),
                place: ring,
                content: PartContent::Slice {
                    size,
                    start: turned as f32,
                    sweep: sweep as f32,
                },
                beside: None,
                grows: self.turn(Grown::Fan, 0),
            });
            turned += sweep;
            let middle = (index as f32 - (self.rows.len() - 1) as f32 / 2.0) * step;
            parts.push(PlannedPart {
                slot: Slot::new(PartRole::Dot, index),
                place: MaskVector::new(dots, middle),
                content: PartContent::Dot { size: dot },
                beside: None,
                grows: None,
            });
            let start = dots + dot / 2.0 + gap;
            let slot = Slot::new(PartRole::Name, index);
            let name = MaskVector::new(start, middle);
            parts.extend(self.words(slot, &row.name, name, PivotSpot::LEFT, names));
            let slot = Slot::new(PartRole::Value, index);
            let value = MaskVector::new(start + names + gap * 2.0 + values, middle);
            let value = self.words(slot, &self.labels[index], value, PivotSpot::RIGHT, values);
            parts.extend(value.map(|part| PlannedPart {
                grows: self.turn(Grown::Count, 0),
                ..part
            }));
        }
        parts
    }
}

/// Идёт ли линия от этой точки вверх в обе стороны. У крайней сторона одна.
fn is_hollow(points: &[MaskVector], index: usize) -> bool {
    let before = index.checked_sub(1).and_then(|before| points.get(before));
    let mut around = before.into_iter().chain(points.get(index + 1)).peekable();
    around.peek().is_some() && around.all(|other| other.y < points[index].y)
}

/// Какую долю пути перо прошло к каждой точке.
fn way_shares(points: &[MaskVector]) -> Vec<f32> {
    let steps = points
        .windows(2)
        .map(|pair| pair[1].minus(pair[0]).length());
    let mut passed = vec![0.0];
    for step in steps {
        passed.push(passed.last().copied().unwrap_or(0.0) + step);
    }
    let whole = passed.last().copied().unwrap_or(0.0).max(f32::MIN_POSITIVE);
    passed.iter().map(|way| way / whole).collect()
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
