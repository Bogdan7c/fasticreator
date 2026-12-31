//! Партитура: как меняются ручки узлов, какие ноты звучат и когда приходят удары. Всё в моментах проекта, поэтому одна
//! партитура годится и карте на 44,1 кГц, и файлу на 48.
//!
//! Правила границ. Точка действует с того отсчёта, который звучит в её момент, включая его. Отсчёт сразу за
//! блоком принадлежит следующему блоку. Если моменты совпали, порядок списка решает: линия приходит к первой
//! из точек, а дальше звучит последняя.
//!
//! Нота и удар — разное. У ноты есть высота и длина, и её поправленный вариант сменяет прежний прямо под звуком. Удар
//! знает только момент и силу: это столкновение в физике или метка, и второй раз он не звучит никогда. Высоту удару
//! даёт ручка узла, а кому нужна мелодия из столкновений, тот пишет в партитуру ноты.
mod carried;
mod events;
mod hits;
mod note;
#[cfg(test)]
mod note_tests;
mod notes;
mod played;
#[cfg(test)]
mod tests;
mod track;
mod voices;

pub use events::{Event, EventKind};
pub use hits::Hit;
pub use note::{Note, NoteId, Notes, Pitch};
pub use notes::{PitchCourse, SoundingNote};
pub use played::{PlayedScore, ScoreError};
pub(crate) use played::{hits_at_once, notes_at_once};
pub(crate) use track::CHANGES_AT_ONCE;
pub use track::Segment;
pub use voices::Ramp;

use crate::{
    graph::NodeKey,
    tempo::{Beat, TempoMap},
    time::ProjectTime,
};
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

/// Удар: столкновение в физике, метка.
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
    /// Один узел играет сразу из многих мест песни: списков у него бывает несколько, и они складываются.
    pub strikes: Vec<Strikes>,
    pub notes: Vec<Notes>,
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

    /// Та же партитура, где узел играет ещё и эти ноты: клип за клипом, повтор за повтором. Состояние узла у них
    /// общее, и хвост одного клипа звучит под следующим.
    #[must_use]
    pub fn plus_notes(mut self, node: NodeKey, list: Vec<Note>) -> Self {
        self.notes.push(Notes { node, list });
        self
    }

    /// Та же партитура, где ручка в секундах всё время держит столько долей такта, как бы ни менялся темп: эхо в
    /// восьмую с точкой, атака в четверть. Прежняя кривая ручки заменяется.
    #[must_use]
    pub fn with_beats(self, node: NodeKey, knob: Id, length: Beat, map: &TempoMap) -> Self {
        let points = map.lasting(length).map(|(at, seconds)| Point {
            at,
            value: seconds as f32,
            course: Course::Step,
        });
        self.with_curve(node, knob, points.collect())
    }
}
