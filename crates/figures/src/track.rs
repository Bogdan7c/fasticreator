//! Путь пера: точки с усами, по которым идёт линия.
use kurbo::{BezPath, Point};
use std::sync::Arc;

/// Точка пути. Усы отсчитываются от неё самой; нулевые усы — это угол.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Knot {
    pub at: [f64; 2],
    pub before: [f64; 2],
    pub after: [f64; 2],
    /// Перо подняли: к этой точке линию от прошлой не ведут.
    pub lifts: bool,
}

essence::essence! {
    struct Knot { at, before, after, lifts }
}

/// Путь от середины фигуры.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub knots: Arc<[Knot]>,
    pub is_closed: bool,
}

essence::essence! {
    struct Track { knots, is_closed }
}

impl Track {
    /// Прямая или дуга, которая в середине отходит от прямой на `bend`.
    pub fn arc(from: [f64; 2], to: [f64; 2], bend: [f64; 2]) -> Self {
        // Дуга проходит через свою середину ровно там, куда её дотянули.
        let whisker = |own: [f64; 2], other: [f64; 2]| {
            [0, 1].map(|axis| {
                let straight = (other[axis] - own[axis]) / 3.0;
                straight + bend[axis] * 4.0 / 3.0
            })
        };
        let is_straight = bend == [0.0; 2];
        let whisker = |own, other| {
            if is_straight {
                [0.0; 2]
            } else {
                whisker(own, other)
            }
        };
        let first = Knot {
            at: from,
            after: whisker(from, to),
            ..Knot::default()
        };
        let last = Knot {
            at: to,
            before: whisker(to, from),
            ..Knot::default()
        };
        Self {
            knots: [first, last].into(),
            is_closed: false,
        }
    }

    pub(crate) fn path(&self) -> BezPath {
        let mut path = BezPath::new();
        let Some(first) = self.knots.first() else {
            return path;
        };
        path.move_to(point(first.at));
        let side = |path: &mut BezPath, from: &Knot, to: &Knot| {
            if from.after == [0.0; 2] && to.before == [0.0; 2] {
                path.line_to(point(to.at));
            } else {
                path.curve_to(
                    tip(from.at, from.after),
                    tip(to.at, to.before),
                    point(to.at),
                );
            }
        };
        for pair in self.knots.windows(2) {
            if pair[1].lifts {
                path.move_to(point(pair[1].at));
                continue;
            }
            side(&mut path, &pair[0], &pair[1]);
        }
        if let (true, Some(last)) = (self.is_closed && self.knots.len() > 1, self.knots.last()) {
            side(&mut path, last, first);
            path.close_path();
        }
        path
    }
}

fn point([x, y]: [f64; 2]) -> Point {
    Point::new(x, y)
}

fn tip(at: [f64; 2], whisker: [f64; 2]) -> Point {
    Point::new(at[0] + whisker[0], at[1] + whisker[1])
}
