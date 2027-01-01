//! Прорисовка: сначала линии, потом заливка. Так рисуют себя и фигура, и все детали графики.
use super::{ClipMotions, MotionKind, Movement, Pose, TextUnit};
use crate::model::time::Time;

/// Как движение Draw обходится с линиями и заливкой.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawStyle {
    /// Что остаётся, когда линии нарисованы.
    pub leaves: Leaves,
    /// На какой доле прорисовки начинает проступать заливка, в процентах.
    pub fill_from: f32,
    /// Толщина линии у детали, у которой своей обводки нет, в пикселях проекта.
    pub pen: f32,
}

essence::essence! {
    struct DrawStyle { leaves, fill_from, pen }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Leaves {
    /// Проступает заливка: рисунок становится таким, какой он есть.
    Fill,
    /// Одни линии: заливки нет до конца клипа.
    Lines,
}

essence::essence! {
    enum Leaves { Fill, Lines }
}

impl Leaves {
    pub const ALL: [Self; 2] = [Self::Fill, Self::Lines];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Fill => "Fill in",
            Self::Lines => "Lines only",
        }
    }
}

impl DrawStyle {
    pub const USUAL: Self = Self {
        leaves: Leaves::Fill,
        fill_from: 60.0,
        pen: 4.0,
    };

    /// Деталь, у которой прошла доля `passed` прорисовки.
    fn sketch(&self, passed: f32) -> Sketch {
        let passed = passed.clamp(0.0, 1.0);
        let lines_until = match self.leaves {
            Leaves::Fill => (self.fill_from / 100.0).clamp(0.0, 1.0),
            // Заливки ждать не надо: линии идут всё движение.
            Leaves::Lines => 1.0,
        };
        let line = if lines_until > 0.0 {
            (passed / lines_until).min(1.0)
        } else {
            1.0
        };
        let fill = match self.leaves {
            Leaves::Fill if lines_until < 1.0 => {
                ((passed - lines_until) / (1.0 - lines_until)).clamp(0.0, 1.0)
            }
            Leaves::Fill if passed >= 1.0 => 1.0,
            Leaves::Fill | Leaves::Lines => 0.0,
        };
        // Под готовой заливкой вспомогательной линии не видно, и её больше нет.
        let pen = (fill < 1.0).then_some(self.pen.max(0.0));
        Sketch {
            line,
            fill,
            pen,
            passed,
        }
    }
}

/// Насколько нарисована одна деталь.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sketch {
    /// Доля линии, от нуля до единицы.
    pub line: f32,
    /// Насколько проступила заливка, от нуля до единицы.
    pub fill: f32,
    /// Толщина линии там, где своей обводки нет. `None` — такая линия не нужна.
    pub pen: Option<f32>,
    /// Какая доля всей прорисовки прошла. Столько нарисовано у линии без заливки: ждать ей некого.
    pub passed: f32,
}

impl Sketch {
    /// Деталь нарисована целиком.
    pub const WHOLE: Self = Self {
        line: 1.0,
        fill: 1.0,
        pen: None,
        passed: 1.0,
    };

    /// Обе прорисовки разом: появление и уход у короткого клипа встречаются.
    fn with(self, other: Self) -> Self {
        Self {
            line: self.line * other.line,
            fill: self.fill * other.fill,
            pen: self.pen.or(other.pen),
            passed: self.passed * other.passed,
        }
    }
}

impl Movement {
    /// Рисует ли движение линии.
    pub fn draws(&self) -> bool {
        self.pose.drawn != Pose::REST.drawn
    }
}

impl ClipMotions {
    /// Рисует ли что-нибудь линии по частям.
    pub fn draws(&self) -> bool {
        self.drawings().next().is_some()
    }

    fn drawings(&self) -> impl Iterator<Item = (&super::Motion, &Movement)> {
        self.active().filter_map(|motion| match motion.kind() {
            MotionKind::Move { movement, .. } if movement.draws() => Some((motion, movement)),
            _ => None,
        })
    }

    /// Насколько нарисована каждая из `parts` деталей клипа длиной `clip` в момент `local`.
    pub fn sketches_at(&self, local: Time, clip: Time, parts: usize) -> Vec<Sketch> {
        let mut sketches = vec![Sketch::WHOLE; parts];
        for (motion, movement) in self.drawings() {
            // Вместе рисуется всё сразу, по очереди — каждая деталь в свой черёд.
            let count = match movement.unit {
                TextUnit::Part => parts,
                _ => 1,
            };
            let poses = self.edge_poses(motion, local, clip, count);
            for (index, known) in sketches.iter_mut().enumerate() {
                let drawn = match &poses {
                    Some(poses) => {
                        let own = if count == 1 { 0 } else { index };
                        poses.get(own).map_or(Pose::REST.drawn, |pose| pose.drawn)
                    }
                    // Движение кончилось или ещё не началось: линии на месте.
                    None => Pose::REST.drawn,
                };
                *known = known.with(movement.draw.sketch(drawn / Pose::REST.drawn));
            }
        }
        sketches
    }
}

#[cfg(test)]
#[path = "sketch_tests.rs"]
mod tests;
