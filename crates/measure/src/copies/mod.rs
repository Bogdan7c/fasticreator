//! Копии: картинка клипа, повторённая много раз.
//!
//! Где стоит каждая копия, считает видеокарта прямо при рисовании (`copies.wgsl`). Здесь та же формула
//! для процессора: рамке выделения и смазу хватает нескольких копий, а не всех. Менять их можно только
//! вместе, за совпадением следит тест `card_and_processor_place_copies_alike`.
mod formulas;
mod guide;
mod queue;
#[cfg(test)]
mod tests;
mod zones;

pub use formulas::{CopyCourse, CopyFormula, CopyFormulas, CopyLane};
pub use guide::{Guide, cells_inside};
pub use queue::{CopyOrder, CopyWave, Stand, WAVE_SEED};
pub use zones::{CopyZone, LEAST_REACH, ZoneOutline};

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
    pub fn guide(&self) -> Option<&Guide> {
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
    pub fn largest(&self) -> f64 {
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
