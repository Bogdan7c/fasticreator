//! Копии: картинка клипа, повторённая много раз.
//!
//! Где стоит каждая копия, считает видеокарта прямо при рисовании (`copies.wgsl`). Здесь та же формула
//! для процессора: рамке выделения и смазу хватает нескольких копий, а не всех. Менять их можно только
//! вместе, за совпадением следит тест `card_and_processor_place_copies_alike`.
use super::Moment;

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
        // От -1 до 1.
        let random = |lane: u32| {
            let place = (index * RANDOM_LANES + lane) as f32;
            f64::from(formula::random(place, self.scatter.seed)) * 2.0 - 1.0
        };
        let offset = [0, 1].map(|axis| {
            place[axis]
                + self.each.offset[axis]
                + self.next.offset[axis] * step
                + self.scatter.offset[axis] * random(axis as u32)
        });
        let faded = 1.0 - self.scatter.opacity * (random(4) + 1.0) / 2.0;
        CopyLook {
            offset,
            turn_degrees: turn
                + self.each.turn_degrees
                + self.next.turn_degrees * step
                + self.scatter.turn_degrees * random(2),
            size: (self.each.size
                * grown(self.next.size, step)
                * (1.0 + self.scatter.size * random(3)))
            .clamp(0.0, LARGEST_SIZE),
            opacity: (self.each.opacity * grown(self.next.opacity, step) * faded).clamp(0.0, 1.0),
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
        (self.each.size * furthest * (1.0 + self.scatter.size.abs())).clamp(0.0, LARGEST_SIZE)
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
