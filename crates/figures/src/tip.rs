//! Концы линии: стрелка, треугольник, точка, черта.
use crate::run::Run;
use kurbo::{BezPath, Cap, Circle, Join, Point, Shape as _, Stroke, StrokeOpts, Vec2, stroke};

/// Чем кончается линия.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tip {
    #[default]
    None,
    /// Две черты углом.
    Arrow,
    /// Залитый треугольник.
    Triangle,
    Dot,
    /// Черта поперёк.
    Bar,
}

/// Длина и половина ширины треугольника и стрелки, в толщинах линии.
const HEAD: [f64; 2] = [4.4, 2.4];
const DOT_RADIUS: f64 = 1.5;
const BAR_HALF: f64 = 1.8;
/// На сколько линия заходит под конец: иначе на стыке осталась бы щель.
const TUCK: f64 = 0.35;

impl Tip {
    /// Сколько пути конец занимает, в толщинах линии.
    pub(crate) const fn length(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Arrow | Self::Triangle => HEAD[0],
            Self::Dot => DOT_RADIUS * 2.0,
            Self::Bar => 1.0,
        }
    }

    /// Насколько конец шире линии в каждую сторону, в её толщинах.
    pub(crate) const fn half_width(self) -> f64 {
        match self {
            Self::None => 0.0,
            // Черты стрелки сами толщиной в линию.
            Self::Arrow => HEAD[1] + 1.0,
            Self::Triangle => HEAD[1],
            Self::Dot => DOT_RADIUS,
            Self::Bar => BAR_HALF,
        }
    }

    /// Где под концом кончается сама линия, в её толщинах от кончика.
    pub(crate) fn inset(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Arrow => arrow_nose(),
            Self::Triangle => HEAD[0] - TUCK,
            Self::Dot => DOT_RADIUS,
            Self::Bar => 0.5,
        }
    }

    /// Контур конца с кончиком в `nose`; `toward` — единичный взгляд наружу.
    pub(crate) fn outline(self, nose: Point, toward: Vec2, width: f64, tolerance: f64) -> BezPath {
        let side = Vec2::new(-toward.y, toward.x);
        let place = |back: f64, aside: f64| nose - toward * (back * width) + side * (aside * width);
        match self {
            Self::None => BezPath::new(),
            Self::Arrow => {
                // Кончик стрелки — острый угол обводки, поэтому сам угол стоит чуть глубже.
                let start = arrow_nose();
                let mut path = BezPath::new();
                path.move_to(place(start + HEAD[0] - 1.0, HEAD[1]));
                path.line_to(place(start, 0.0));
                path.line_to(place(start + HEAD[0] - 1.0, -HEAD[1]));
                let style = Stroke::new(width)
                    .with_caps(Cap::Butt)
                    .with_join(Join::Miter);
                stroke(path, &style, &StrokeOpts::default(), tolerance)
            }
            Self::Triangle => polygon([
                place(0.0, 0.0),
                place(HEAD[0], HEAD[1]),
                place(HEAD[0], -HEAD[1]),
            ]),
            Self::Dot => Circle::new(place(DOT_RADIUS, 0.0), DOT_RADIUS * width).to_path(tolerance),
            Self::Bar => polygon([
                place(0.0, BAR_HALF),
                place(0.0, -BAR_HALF),
                place(1.0, -BAR_HALF),
                place(1.0, BAR_HALF),
            ]),
        }
    }
}

/// Насколько угол обводки выступает за угол, по которому её ведут.
fn arrow_nose() -> f64 {
    let half_angle = (HEAD[1] / (HEAD[0] - 1.0)).atan();
    0.5 / half_angle.sin()
}

fn polygon<const N: usize>(points: [Point; N]) -> BezPath {
    let mut path = BezPath::new();
    for (index, point) in points.into_iter().enumerate() {
        if index == 0 {
            path.move_to(point);
        } else {
            path.line_to(point);
        }
    }
    path.close_path();
    path
}

/// Куда смотрит конец куска: по его последнему отрезку длиной `length`, а не по последней точке —
/// на крутой дуге стрелка иначе отвернулась бы от линии.
pub(crate) fn facing(run: &Run, nose: f64, length: f64, is_last: bool) -> Vec2 {
    let back = if is_last {
        nose - length
    } else {
        nose + length
    };
    let way = run.at(nose) - run.at(back);
    if way.hypot() > 0.0 {
        way.normalize()
    } else {
        Vec2::new(1.0, 0.0)
    }
}
