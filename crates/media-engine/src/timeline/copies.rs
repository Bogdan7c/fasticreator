//! Копии: картинка клипа, повторённая много раз.
//!
//! Где стоит каждая копия, считает видеокарта прямо при рисовании (`copies.wgsl`). Здесь та же формула
//! для процессора: рамке выделения и смазу хватает нескольких копий, а не всех. Менять их можно только
//! вместе, за совпадением следит тест `card_and_processor_place_copies_alike`.
use super::Moment;
use formula::{Formula, Input, Surroundings};
use std::sync::Arc;

/// Больше копий за раз не рисуем. Это защита видеокарты от опечатки, а не вкус: миллион точек она
/// расставляет за пять миллисекунд.
pub const MOST_COPIES: u32 = 1_000_000;

/// Как копии расставлены.
#[derive(Clone, Copy, Debug, PartialEq)]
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
}

/// Сдвиг, поворот, размер и видимость одной копии.
#[derive(Clone, Copy, Debug, PartialEq)]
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
        CopyLook {
            offset,
            turn_degrees: turn
                + each.turn_degrees
                + self.next.turn_degrees * step
                + self.scatter.turn_degrees * random(2),
            size: (each.size * grown(self.next.size, step) * (1.0 + self.scatter.size * random(3)))
                .clamp(0.0, LARGEST_SIZE),
            opacity: (each.opacity * grown(self.next.opacity, step) * faded).clamp(0.0, 1.0),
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
        match self.arrangement {
            Arrangement::Grid { columns, spacing } => {
                let columns = columns.max(1);
                let rows = self.count().div_ceil(columns).max(1);
                let cell = [index % columns, index / columns];
                let sides = [columns, rows];
                let place = [0, 1].map(|axis| {
                    (f64::from(cell[axis]) - f64::from(sides[axis] - 1) / 2.0) * spacing[axis]
                });
                (place, 0.0)
            }
            Arrangement::Circle {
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
        (own * furthest * (1.0 + self.scatter.size.abs())).clamp(0.0, LARGEST_SIZE)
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
        if let Arrangement::Grid { columns, .. } = self.arrangement {
            let first_in_last_row = last / columns.max(1) * columns.max(1);
            found.extend([columns.max(1) - 1, first_in_last_row, last]);
        }
        found.retain(|index| *index < count);
        found.sort_unstable();
        found.dedup();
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
