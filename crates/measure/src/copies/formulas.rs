//! Формулы ручек «у каждой копии»: своё значение от номера.
use formula::{Formula, Input, Surroundings};
use std::sync::Arc;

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
    pub(super) fn answer(&self, index: u32, count: u32) -> [f64; 2] {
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
