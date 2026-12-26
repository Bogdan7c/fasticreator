//! Копии: картинка клипа, повторённая много раз.
//!
//! Где стоит каждая копия, считает видеокарта прямо при рисовании (`copies.wgsl`). Здесь та же формула
//! для процессора: рамке выделения и смазу хватает нескольких копий, а не всех. Менять их можно только
//! вместе, за совпадением следит тест `card_and_processor_place_copies_alike`.
mod queue;
mod zones;

pub(crate) use queue::WAVE_SEED;
pub use queue::{CopyOrder, CopyWave};
pub(crate) use zones::LEAST_REACH;
pub use zones::{CopyZone, ZoneOutline};

use super::{
    BentLine, GuideLead, Moment,
    lead::{combined, reversed},
};
use formula::{Formula, Input, Surroundings};
use std::sync::Arc;

/// Больше копий за раз не рисуем. Это защита видеокарты от опечатки, а не вкус: миллион точек она
/// расставляет за пять миллисекунд.
pub const MOST_COPIES: u32 = 1_000_000;

/// Как копии расставлены.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrangement {
    /// Строками, середина сетки — середина клипа.
    Grid {
        columns: u32,
        /// От середины копии до середины соседней, в пикселях проекта.
        spacing: [f64; 2],
    },
    /// По окружности от верхней точки по часовой стрелке.
    Circle {
        radius: f64,
        start_degrees: f64,
        /// Какую часть круга занять. У полного круга последняя копия не ложится на первую.
        arc_degrees: f64,
        /// Копия повёрнута вслед за своим местом на круге.
        turns_along: bool,
    },
    /// Через равные промежутки вдоль чужой линии или края фигуры.
    Along {
        guide: Arc<Guide>,
        /// Насколько все сдвинуты по линии: единица — вся её длина.
        slide: f64,
        turns_along: bool,
    },
    /// Сеткой внутри чужой фигуры. Копии снаружи не видны, но номера у них есть.
    Inside {
        guide: Arc<Guide>,
        spacing: [f64; 2],
    },
}

impl Arrangement {
    /// Чужая фигура, по которой стоят копии.
    pub(crate) fn guide(&self) -> Option<&Guide> {
        match self {
            Self::Along { guide, .. } | Self::Inside { guide, .. } => Some(guide),
            Self::Grid { .. } | Self::Circle { .. } => None,
        }
    }

    pub fn inside(guide: Arc<Guide>, spacing: [f64; 2]) -> Self {
        Self::Inside { guide, spacing }
    }

    /// Сколько копий нужно самой расстановке: сетка внутри фигуры закрывает её целиком. У остальных число
    /// выбирает человек, и здесь единица.
    pub fn usual_count(&self) -> u32 {
        match self {
            Self::Inside { guide, spacing } => {
                let ([columns, rows], _) = cells_inside(guide, *spacing);
                columns.saturating_mul(rows)
            }
            _ => 1,
        }
    }
}

/// Чужая фигура или линия отрезками, в точках клипа с копиями.
#[derive(Clone, PartialEq)]
pub struct Guide {
    segments: Vec<[f32; 4]>,
    /// Длина линии от начала до конца каждого отрезка.
    reached: Vec<f32>,
    is_closed: bool,
    /// Фигуру ведёт физика: где она сейчас, знает видеокарта, а отрезки помнят, какой её нарисовали.
    lead: Option<Box<GuideLead>>,
}

/// Отрезков бывают тысячи: словами о фигуре сказано только то, что можно прочесть.
impl std::fmt::Debug for Guide {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guide")
            .field("segments", &self.segments.len())
            .field("length", &self.length())
            .field("is_closed", &self.is_closed)
            .field("lead", &self.lead)
            .finish()
    }
}

impl Guide {
    /// `None` — отрезков нет или их длина не число.
    pub fn new(segments: Vec<[f32; 4]>) -> Option<Self> {
        /// Точки ближе этого — одна и та же.
        const SAME: f32 = 0.01;
        let mut whole = 0.0;
        let reached: Vec<f32> = segments
            .iter()
            .map(|[x0, y0, x1, y1]| {
                whole += (x1 - x0).hypot(y1 - y0);
                whole
            })
            .collect();
        let (first, last) = (segments.first()?, segments.last()?);
        let is_closed = (first[0] - last[2]).hypot(first[1] - last[3]) < SAME;
        (whole.is_finite() && whole > 0.0).then_some(Self {
            is_closed,
            reached,
            segments,
            lead: None,
        })
    }

    /// Та же фигура, но стоит она там, куда её увела физика.
    #[must_use]
    pub fn led(self, lead: GuideLead) -> Self {
        Self {
            is_closed: self.is_closed && lead.line.is_none(),
            lead: Some(Box::new(lead)),
            ..self
        }
    }

    pub fn lead(&self) -> Option<&GuideLead> {
        self.lead.as_deref()
    }

    /// Та же ли это фигура, если забыть о физике.
    pub(crate) fn looks_like(&self, other: &Self) -> bool {
        self.segments == other.segments
    }

    /// Фигура без физики: такой её нарисовали.
    pub(crate) fn at_rest(&self) -> Self {
        Self {
            lead: None,
            ..self.clone()
        }
    }

    /// Та же линия там, куда её уводит плоский перевод `[a, b, c, d, e, f]`: `(a·x + b·y + e, c·x + d·y + f)`.
    /// `None` — он сжал её в точку.
    pub fn placed(&self, [a, b, c, d, e, f]: [f64; 6]) -> Option<Self> {
        let place = |x: f32, y: f32| {
            let (x, y) = (f64::from(x), f64::from(y));
            [a * x + b * y + e, c * x + d * y + f].map(|side| side as f32)
        };
        let segments = self.segments.iter().map(|[x0, y0, x1, y1]| {
            let ([x0, y0], [x1, y1]) = (place(*x0, *y0), place(*x1, *y1));
            [x0, y0, x1, y1]
        });
        let placed = Self::new(segments.collect())?;
        let Some(lead) = self.lead() else {
            return Some(placed);
        };
        let onto = [[a, b, e], [c, d, f]].map(|row| row.map(|number| number as f32));
        let line = lead.line.clone().map(|line| BentLine {
            to_clip: combined(onto, line.to_clip),
            ..line
        });
        Some(placed.led(GuideLead {
            line,
            to_frame: combined(lead.to_frame, reversed(onto)?),
            ..lead.clone()
        }))
    }

    pub(crate) fn segments(&self) -> &[[f32; 4]] {
        &self.segments
    }

    pub(crate) fn reached(&self) -> &[f32] {
        &self.reached
    }

    pub(crate) const fn is_closed(&self) -> bool {
        self.is_closed
    }

    fn length(&self) -> f32 {
        self.reached.last().copied().unwrap_or(0.0)
    }

    /// Левый верхний и правый нижний углы.
    pub(crate) fn bounds(&self) -> [f64; 4] {
        let start = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        self.segments.iter().fold(start, |known, segment| {
            let [x0, y0, x1, y1] = segment.map(f64::from);
            [
                known[0].min(x0).min(x1),
                known[1].min(y0).min(y1),
                known[2].max(x0).max(x1),
                known[3].max(y0).max(y1),
            ]
        })
    }

    fn farthest_from(&self, [x, y]: [f64; 2]) -> f64 {
        let corners = self.segments.iter();
        let away =
            corners.map(|[at_x, at_y, ..]| (f64::from(*at_x) - x).hypot(f64::from(*at_y) - y));
        away.fold(0.0, f64::max)
    }

    /// Место на доле `share` длины и направление линии там. То же, что `along_guide` в `copies.wgsl`.
    fn along(&self, share: f64) -> ([f64; 2], f64) {
        /// Ближе этого к концу линии доля считается единицей, как и в шейдере.
        const AT_THE_END: f64 = 1e-5;
        let share = if (share - 1.0).abs() < AT_THE_END {
            if self.is_closed { 0.0 } else { 1.0 }
        } else if (0.0..=1.0).contains(&share) {
            share
        } else {
            share - share.floor()
        };
        let wanted = share * f64::from(self.length());
        let place = self
            .reached
            .partition_point(|reached| f64::from(*reached) < wanted);
        let place = place.min(self.segments.len() - 1);
        let before = place
            .checked_sub(1)
            .map_or(0.0, |before| self.reached[before]);
        let own = f64::from(self.reached[place] - before).max(1e-6);
        let part = ((wanted - f64::from(before)) / own).clamp(0.0, 1.0);
        let [x0, y0, x1, y1] = self.segments[place].map(f64::from);
        let at = [x0 + (x1 - x0) * part, y0 + (y1 - y0) * part];
        (at, (y1 - y0).atan2(x1 - x0).to_degrees())
    }

    /// Номера клеток сетки, которые внутри фигуры стоят дальше всех: по ним видно, где кончается стена.
    fn cells_at_the_edge(&self, spacing: [f64; 2]) -> Vec<u32> {
        const DIRECTIONS: u32 = 16;
        /// В остром углу клетка находится не сразу: столько шагов идут от него к середине.
        const STEPS: u32 = 24;
        let ([columns, rows], middle) = cells_inside(self, spacing);
        let step = spacing.map(|step| step.abs().max(LEAST_SPACING));
        let farthest = |direction: u32| {
            let angle = f64::from(direction) / f64::from(DIRECTIONS) * std::f64::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let corners = self.segments.iter();
            let corners = corners.map(|[x, y, ..]| [f64::from(*x), f64::from(*y)]);
            corners.max_by(|one, other| {
                let reach = |[x, y]: &[f64; 2]| x * cos + y * sin;
                reach(one).total_cmp(&reach(other))
            })
        };
        let cell_inside = |corner: [f64; 2]| {
            let away = [0, 1].map(|axis| (middle[axis] - corner[axis]) / step[axis]);
            let length = away[0].abs().max(away[1].abs()).max(1.0);
            (0..STEPS).find_map(|number| {
                let share = (f64::from(number) / length).min(1.0);
                let cell = [0, 1].map(|axis| (away[axis] * (share - 1.0)).round());
                let place = [0, 1].map(|axis| middle[axis] + cell[axis] * step[axis]);
                let side = |axis: usize, count: u32| {
                    // Отрицательный шаг кладёт сетку с другого края.
                    let along = cell[axis] * spacing[axis].signum() + f64::from(count - 1) / 2.0;
                    (0.0..f64::from(count))
                        .contains(&along)
                        .then_some(along as u32)
                };
                let (column, row) = (side(0, columns)?, side(1, rows)?);
                self.contains(place).then_some(row * columns + column)
            })
        };
        (0..DIRECTIONS)
            .filter_map(farthest)
            .filter_map(cell_inside)
            .collect()
    }

    /// Внутри ли фигуры эта точка: сколько раз её край обходит точку кругом.
    fn contains(&self, [x, y]: [f64; 2]) -> bool {
        let turns = self.segments.iter().map(|segment| {
            let [x0, y0, x1, y1] = segment.map(f64::from);
            if (y0 <= y) == (y1 <= y) || x0 + (y - y0) / (y1 - y0) * (x1 - x0) <= x {
                return 0;
            }
            if y1 > y0 { 1 } else { -1 }
        });
        turns.sum::<i32>() != 0
    }
}

/// Сетка внутри фигуры: столбцы, строки и её середина. Она закрывает фигуру целиком.
pub(crate) fn cells_inside(guide: &Guide, spacing: [f64; 2]) -> ([u32; 2], [f64; 2]) {
    let [left, top, right, bottom] = guide.bounds();
    let count = |length: f64, step: f64| {
        // Нечётное число: одна копия всегда стоит посередине.
        let half = (length / 2.0 / step.abs().max(LEAST_SPACING)).floor();
        half.min(f64::from(MOST_COPIES)) as u32 * 2 + 1
    };
    let cells = [
        count(right - left, spacing[0]),
        count(bottom - top, spacing[1]),
    ];
    (cells, [(left + right) / 2.0, (top + bottom) / 2.0])
}

/// Теснее копии внутри фигуры не стоят: с нулевым шагом их было бы бесконечно много.
const LEAST_SPACING: f64 = 0.5;

/// Сдвиг, поворот, размер и видимость одной копии.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CopyLook {
    /// В пикселях проекта.
    pub offset: [f64; 2],
    pub turn_degrees: f64,
    /// Доля прежнего размера.
    pub size: f64,
    pub opacity: f64,
}

impl CopyLook {
    /// Ничего не меняет.
    pub const PLAIN: Self = Self {
        offset: [0.0; 2],
        turn_degrees: 0.0,
        size: 1.0,
        opacity: 1.0,
    };

    /// Где окажется точка картинки, если считать от середины клипа.
    pub fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (sin, cos) = self.turn_degrees.to_radians().sin_cos();
        [
            (cos * x - sin * y) * self.size + self.offset[0],
            (sin * x + cos * y) * self.size + self.offset[1],
        ]
    }
}

/// На сколько копии отличаются случайно: в обе стороны от своего места.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CopyScatter {
    pub offset: [f64; 2],
    pub turn_degrees: f64,
    /// Доли размера и видимости: 0.3 — от семидесяти процентов до ста тридцати.
    pub size: f64,
    /// Видимость только убывает.
    pub opacity: f64,
    /// С другим числом те же копии разойдутся иначе.
    pub seed: f32,
}

/// Одно из чисел, которые спрашивает формула копии.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CopyLane {
    /// Номер копии с нуля.
    Index,
    Count,
    /// Одинаковое у всех копий.
    Same(f32),
}

/// Движение чужой ручки, записанное через равные промежутки. За краями оно стоит.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyCourse {
    /// Секунда первой записи от начала клипа и сколько секунд между соседними.
    pub from: f32,
    pub step: f32,
    pub samples: Arc<[f32]>,
}

impl CopyCourse {
    /// То же, что `course_at` в `copies.wgsl`.
    fn at(&self, seconds: f32) -> f32 {
        let last = self.samples.len().saturating_sub(1) as f32;
        let place = ((seconds - self.from) / self.step).clamp(0.0, last);
        let read = |place: f32| self.samples.get(place as usize).copied().unwrap_or(0.0);
        let (one, other) = (read(place.floor()), read(place.ceil()));
        one + (other - one) * place.fract()
    }
}

/// Формула ручки, у которой каждая копия получает своё значение.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyFormula {
    pub formula: Arc<Formula>,
    /// По порядку [`Formula::inputs`].
    pub lanes: Vec<CopyLane>,
    /// По порядку [`Formula::other_moments`].
    pub courses: Vec<CopyCourse>,
    /// Пределы ручки в её единицах и на что умножить ответ, чтобы вышли единицы движка.
    pub limits: [f32; 2],
    pub unit: f32,
}

impl CopyFormula {
    /// Ответ для одной копии.
    fn answer(&self, index: u32, count: u32) -> [f64; 2] {
        let around = CopyAround {
            formula: self,
            index: index as f32,
            count: count as f32,
        };
        let answer = self.formula.now(&around);
        let [least, most] = self.limits;
        let part = |place: usize| {
            let part = answer.parts().get(place).copied().unwrap_or(0.0);
            f64::from(part.clamp(least, most) * self.unit)
        };
        [part(0), part(1)]
    }
}

struct CopyAround<'a> {
    formula: &'a CopyFormula,
    index: f32,
    count: f32,
}

impl Surroundings for CopyAround<'_> {
    fn input(&self, input: Input) -> f32 {
        let mut inputs = self.formula.formula.inputs().iter();
        let place = inputs.position(|known| *known == input);
        match place.and_then(|place| self.formula.lanes.get(place)) {
            Some(CopyLane::Index) => self.index,
            Some(CopyLane::Count) => self.count,
            Some(CopyLane::Same(number)) => *number,
            None => 0.0,
        }
    }

    fn read(&self, number: usize, part: usize, seconds: f32) -> f32 {
        let moments = self.formula.formula.other_moments();
        let place = moments.iter().position(|known| *known == (number, part));
        let course = place.and_then(|place| self.formula.courses.get(place));
        course.map_or(0.0, |course| course.at(seconds))
    }
}

/// Формулы ручек «у каждой копии». `None` — значение у всех одно, оно лежит в [`CopiesLook::each`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CopyFormulas {
    pub offset: Option<CopyFormula>,
    pub turn: Option<CopyFormula>,
    pub size: Option<CopyFormula>,
    pub opacity: Option<CopyFormula>,
}

/// Вид всех копий в один момент.
#[derive(Clone, Debug, PartialEq)]
pub struct CopiesLook {
    pub count: u32,
    pub arrangement: Arrangement,
    /// Что сделать с каждой.
    pub each: CopyLook,
    /// На сколько каждая следующая отличается от предыдущей.
    pub next: CopyLook,
    pub scatter: CopyScatter,
    pub formulas: CopyFormulas,
    /// Движения, которые идут по копиям одно за другим.
    pub waves: Vec<CopyWave>,
    pub zones: Vec<CopyZone>,
}

/// Дорожки случайных чисел одной копии: сдвиг не должен повторять поворот.
const RANDOM_LANES: u32 = 5;

impl CopiesLook {
    pub fn count(&self) -> u32 {
        self.count.min(MOST_COPIES)
    }

    /// Копия с номером `index`, считая с нуля.
    pub fn copy(&self, index: u32) -> CopyLook {
        let step = f64::from(index);
        let (place, turn) = self.arranged(index);
        if let Arrangement::Inside { guide, .. } = &self.arrangement
            && !guide.contains(place)
        {
            return CopyLook {
                offset: place,
                opacity: 0.0,
                ..CopyLook::PLAIN
            };
        }
        let each = self.each_of(index);
        // От -1 до 1.
        let random = |lane: u32| {
            let place = (index * RANDOM_LANES + lane) as f32;
            f64::from(formula::random(place, self.scatter.seed)) * 2.0 - 1.0
        };
        let offset = [0, 1].map(|axis| {
            place[axis]
                + each.offset[axis]
                + self.next.offset[axis] * step
                + self.scatter.offset[axis] * random(axis as u32)
        });
        let faded = 1.0 - self.scatter.opacity * (random(4) + 1.0) / 2.0;
        let waved = self.waved(index, place);
        // Зона смотрит, где копия стоит, пока движения её не тронули: летящая копия не должна в ней мигать.
        let zoned = self.zoned(offset);
        CopyLook {
            offset: [0, 1].map(|axis| offset[axis] + waved.offset[axis] + zoned.offset[axis]),
            turn_degrees: turn
                + waved.turn_degrees
                + zoned.turn_degrees
                + each.turn_degrees
                + self.next.turn_degrees * step
                + self.scatter.turn_degrees * random(2),
            size: (each.size
                * waved.size
                * zoned.size
                * grown(self.next.size, step)
                * (1.0 + self.scatter.size * random(3)))
            .clamp(0.0, LARGEST_SIZE),
            opacity: (each.opacity
                * waved.opacity
                * zoned.opacity
                * grown(self.next.opacity, step)
                * faded)
                .clamp(0.0, 1.0),
        }
    }

    /// Что ручки «у каждой копии» велят этой.
    fn each_of(&self, index: u32) -> CopyLook {
        let CopyFormulas {
            offset,
            turn,
            size,
            opacity,
        } = &self.formulas;
        let answer = |formula: &Option<CopyFormula>| {
            let formula = formula.as_ref()?;
            Some(formula.answer(index, self.count()))
        };
        let number = |formula, own| answer(formula).map_or(own, |[number, _]| number);
        CopyLook {
            offset: answer(offset).unwrap_or(self.each.offset),
            turn_degrees: number(turn, self.each.turn_degrees),
            size: number(size, self.each.size),
            opacity: number(opacity, self.each.opacity),
        }
    }

    fn arranged(&self, index: u32) -> ([f64; 2], f64) {
        match &self.arrangement {
            Arrangement::Grid { columns, spacing } => {
                let columns = (*columns).max(1);
                let rows = self.count().div_ceil(columns).max(1);
                let cell = [index % columns, index / columns];
                let sides = [columns, rows];
                let place = [0, 1].map(|axis| {
                    (f64::from(cell[axis]) - f64::from(sides[axis] - 1) / 2.0) * spacing[axis]
                });
                (place, 0.0)
            }
            &Arrangement::Circle {
                radius,
                start_degrees,
                arc_degrees,
                turns_along,
            } => {
                let gaps = if arc_degrees.abs() >= 360.0 {
                    self.count()
                } else {
                    self.count().saturating_sub(1)
                };
                let share = f64::from(index) / f64::from(gaps.max(1));
                let degrees = start_degrees + arc_degrees * share;
                let (sin, cos) = degrees.to_radians().sin_cos();
                let turn = if turns_along { degrees } else { 0.0 };
                ([radius * sin, -radius * cos], turn)
            }
            Arrangement::Along {
                guide,
                slide,
                turns_along,
            } => {
                let gaps = if guide.is_closed() {
                    self.count()
                } else {
                    self.count().saturating_sub(1)
                };
                let share = f64::from(index) / f64::from(gaps.max(1)) + slide;
                let (place, degrees) = guide.along(share);
                (place, if *turns_along { degrees } else { 0.0 })
            }
            Arrangement::Inside { guide, spacing } => {
                let ([columns, rows], middle) = cells_inside(guide, *spacing);
                let cell = [index % columns, index / columns];
                let sides = [columns, rows];
                let place = [0, 1].map(|axis| {
                    let from_middle = f64::from(cell[axis]) - f64::from(sides[axis] - 1) / 2.0;
                    middle[axis] + from_middle * spacing[axis]
                });
                (place, 0.0)
            }
        }
    }

    /// Самая крупная копия: в таком размере рисуют картинку, чтобы она осталась чёткой.
    pub(crate) fn largest(&self) -> f64 {
        let last = f64::from(self.count().saturating_sub(1));
        let furthest = grown(self.next.size, last).max(1.0);
        let own = if self.formulas.size.is_some() {
            // Формула бывает любой: смотрим на неё в нескольких десятках мест.
            let outposts = self.outposts().into_iter();
            outposts.fold(0.0, |largest: f64, index| {
                largest.max(self.each_of(index).size)
            })
        } else {
            self.each.size
        };
        (own * furthest * self.growth_on_the_way() * (1.0 + self.scatter.size.abs()))
            .clamp(0.0, LARGEST_SIZE)
    }

    /// Номера копий, по которым видно, где лежат все: края сетки и ровный ряд между ними. Их всегда
    /// немного, сколько бы ни было самих копий.
    pub fn outposts(&self) -> Vec<u32> {
        const EVENLY: u32 = 96;
        let count = self.count();
        let Some(last) = count.checked_sub(1) else {
            return Vec::new();
        };
        let mut found: Vec<u32> = (0..EVENLY.min(count))
            .map(|step| {
                (u64::from(last) * u64::from(step) / u64::from(EVENLY.min(count).max(2) - 1)) as u32
            })
            .collect();
        if let Arrangement::Grid { columns, .. } = &self.arrangement {
            let columns = *columns;
            let first_in_last_row = last / columns.max(1) * columns.max(1);
            found.extend([columns.max(1) - 1, first_in_last_row, last]);
        }
        if let Arrangement::Inside { guide, spacing } = &self.arrangement {
            // По номерам края фигуры не угадать: идут от самых дальних её углов.
            found.extend(guide.cells_at_the_edge(*spacing));
        }
        found.retain(|index| *index < count);
        found.sort_unstable();
        found.dedup();
        if matches!(self.arrangement, Arrangement::Inside { .. }) {
            found.retain(|index| self.copy(*index).opacity > 0.0);
        }
        found
    }
}

/// Крупнее копия не бывает: дальше растёт только работа видеокарты.
const LARGEST_SIZE: f64 = 100.0;

/// Множитель, применённый `steps` раз.
fn grown(factor: f64, steps: f64) -> f64 {
    if factor == 1.0 {
        1.0
    } else {
        factor.max(0.0).powf(steps)
    }
}

/// Отвечает, как стоят копии в конкретный момент проекта.
pub trait CopiesSource: Send + Sync + std::fmt::Debug {
    fn copies_at(&self, at: Moment<'_>) -> CopiesLook;
}
