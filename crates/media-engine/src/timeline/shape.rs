//! Фигура: прямоугольник, круг, звезда. Размеры — в пикселях проекта, отсчёт от середины кадра.
use super::Moment;
use crate::time::{MediaRange, MediaTime};
pub use figures::{
    Cap as LineCap, Dashes as LineDashes, Figure as ShapeFigure, Join as LineJoin,
    Knot as TrackKnot, Line as ShapeLine, Side as LineSide, Tip as LineTip, Track as ShapeTrack,
};
use property::Gradient;
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientCourse {
    /// Через всю фигуру под углом.
    Straight,
    /// От середины к краям.
    Round,
}

/// Чем закрашена область. Цвета — какими их видно на экране, с непрозрачностью.
#[derive(Clone, Debug, PartialEq)]
pub enum ShapeInk {
    Flat([f32; 4]),
    Gradient {
        colors: Gradient,
        course: GradientCourse,
        angle_degrees: f64,
    },
}

/// Чем нарисована линия.
#[derive(Clone, Debug, PartialEq)]
pub enum LineInk {
    Flat([f32; 4]),
    /// Цвета сменяют друг друга вдоль линии.
    Along(Gradient),
}

/// Фигура в один момент времени.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeLook {
    pub figure: ShapeFigure,
    pub size: [f64; 2],
    /// Куда сдвинута середина фигуры от середины клипа.
    pub shift: [f64; 2],
    pub fill: Option<ShapeInk>,
    pub line: Option<(ShapeLine, LineInk)>,
}

/// Отвечает, как выглядит фигура в конкретный момент проекта.
pub trait ShapeSource: Send + Sync + std::fmt::Debug {
    fn look_at(&self, at: Moment<'_>) -> ShapeLook;
}

#[derive(Clone, Debug)]
pub enum ShapeContent {
    Constant(Box<ShapeLook>),
    Animated(Arc<dyn ShapeSource>),
}

/// Во сколько моментов смотрят на фигуру, пока открыт затвор: ей нужна картинка, в которую она
/// поместится в каждый из них.
const ROOM_LOOKS: i64 = 4;

impl ShapeContent {
    pub fn at<'a>(&self, at: impl Into<Moment<'a>>) -> Cow<'_, ShapeLook> {
        match self {
            Self::Constant(look) => Cow::Borrowed(look),
            Self::Animated(source) => Cow::Owned(source.look_at(at.into())),
        }
    }

    pub(crate) const fn changes(&self) -> bool {
        matches!(self, Self::Animated(_))
    }

    /// Стороны поля с серединой в середине клипа, в которое фигура помещается всё это время.
    /// `moment` ставит время клипа внутрь монтажей, в которых он лежит.
    pub(crate) fn room<'a>(
        &self,
        during: MediaRange,
        moment: impl Fn(MediaTime) -> Moment<'a>,
    ) -> [f64; 2] {
        let looks = if self.changes() { ROOM_LOOKS } else { 0 };
        let length = during.duration().ticks();
        let sides = (0..=looks).map(|look| {
            let passed = MediaTime::from_ticks(length * look / ROOM_LOOKS);
            self.at(moment(during.start.saturating_add(passed))).room()
        });
        sides.fold([0.0; 2], |known, now| {
            [known[0].max(now[0]), known[1].max(now[1])]
        })
    }
}

impl ShapeLook {
    /// Стороны поля с серединой в середине клипа, в которое помещаются и фигура, и её обводка.
    fn room(&self) -> [f64; 2] {
        // Хвост выноски и форма на полпути выходят за рамку размера.
        let beyond = match &self.figure {
            ShapeFigure::Callout { tail, .. } => tail.map(f64::abs),
            ShapeFigure::Between(_) => {
                let [low, high] = self.figure.bounds(self.size).unwrap_or_default();
                [0, 1].map(|axis| low[axis].abs().max(high[axis].abs()))
            }
            _ => [0.0; 2],
        };
        [0, 1].map(|axis| {
            let line = self.line.as_ref().map_or(0.0, |(line, _)| {
                let stretch = line.stretch[axis].max(f64::MIN_POSITIVE);
                figures::reach(line) / stretch
            });
            let half = (self.size[axis] / 2.0).max(beyond[axis]);
            2.0 * (self.shift[axis].abs() + half + line)
        })
    }

    /// Углы рамки фигуры от середины клипа.
    pub(crate) fn corners(&self) -> [[f64; 2]; 4] {
        let [x, y] = self.size.map(|side| side / 2.0);
        [[-x, -y], [x, -y], [x, y], [-x, y]]
            .map(|[across, down]| [self.shift[0] + across, self.shift[1] + down])
    }
}
