//! Партитура: как меняются ручки узлов и когда приходят удары. Всё в моментах проекта, поэтому одна
//! партитура годится и карте на 44,1 кГц, и файлу на 48.
//!
//! Правила границ. Точка действует с того отсчёта, который звучит в её момент, включая его. Отсчёт сразу за
//! блоком принадлежит следующему блоку. Если моменты совпали, порядок списка решает: линия приходит к первой
//! из точек, а дальше звучит последняя.
mod played;
#[cfg(test)]
mod tests;
mod track;

pub(crate) use played::hits_at_once;
pub use played::{Hit, PlayedScore, ScoreError};
pub(crate) use track::CHANGES_AT_ONCE;
pub use track::Segment;

use crate::{graph::NodeKey, time::ProjectTime};
use property::Id;

/// Как значение идёт до следующей точки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    /// Стоит на месте и меняется скачком.
    Step,
    /// Идёт по прямой. Целые числа, списки и выключатели всё равно меняются скачком.
    Line,
}

/// Точка кривой. Число — в единицах ручки: проценты, герцы, секунды.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: ProjectTime,
    pub value: f32,
    pub course: Course,
}

/// Кривая одной ручки. До первой точки и после последней значение стоит.
#[derive(Clone, Debug, PartialEq)]
pub struct Automation {
    pub node: NodeKey,
    pub knob: Id,
    pub points: Vec<Point>,
}

/// Удар: столкновение в физике, нота, метка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// Устойчивый номер: перенесённый удар остаётся собой и не звучит дважды.
    pub id: u64,
    pub at: ProjectTime,
    /// Сила; единица — обычная.
    pub strength: f32,
}

/// Удары одного узла.
#[derive(Clone, Debug, PartialEq)]
pub struct Strikes {
    pub node: NodeKey,
    pub list: Vec<Strike>,
}

/// Вся партитура графа. Ручка, которой здесь нет, стоит на заводском значении.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub automation: Vec<Automation>,
    pub strikes: Vec<Strikes>,
}

impl Score {
    /// Та же партитура, где ручка всё время стоит на `value`.
    #[must_use]
    pub fn with_knob(self, node: NodeKey, knob: Id, value: f32) -> Self {
        let start = Point {
            at: ProjectTime::ZERO,
            value,
            course: Course::Step,
        };
        self.with_curve(node, knob, vec![start])
    }

    /// Та же партитура, где ручка идёт по этим точкам. Прежняя кривая ручки заменяется.
    #[must_use]
    pub fn with_curve(mut self, node: NodeKey, knob: Id, points: Vec<Point>) -> Self {
        self.automation
            .retain(|known| (known.node, known.knob) != (node, knob));
        self.automation.push(Automation { node, knob, points });
        self
    }

    #[must_use]
    pub fn with_strikes(mut self, node: NodeKey, list: Vec<Strike>) -> Self {
        self.strikes.retain(|known| known.node != node);
        self.strikes.push(Strikes { node, list });
        self
    }
}
