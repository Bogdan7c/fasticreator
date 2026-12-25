//! Кривые файла точками с усами, как у нашего пера.
use figures::{Knot, Track};
use usvg::tiny_skia_path::{Path, PathSegment, Point, Transform};

/// Ближе этой доли размера контура его концы считаются одной точкой.
const SAME_SHARE: f64 = 1e-6;

/// Контуры пути на листе.
pub(crate) fn tracks_of(path: &Path, onto: Transform) -> Vec<Track> {
    let place = |mut point: Point| {
        onto.map_point(&mut point);
        [f64::from(point.x), f64::from(point.y)]
    };
    let bounds = path.bounds();
    let same = f64::from(bounds.width().max(bounds.height())) * SAME_SHARE;
    let mut tracks = Vec::new();
    let mut knots: Vec<Knot> = Vec::new();
    let mut finish = |knots: &mut Vec<Knot>, is_closed: bool| {
        let mut knots = std::mem::take(knots);
        if is_closed {
            join_ends(&mut knots, same);
        }
        // Одна точка ничего не рисует: такие остаются от пустых `M`.
        if knots.len() > 1 {
            tracks.push(Track {
                knots: knots.into(),
                is_closed,
            });
        }
    };
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(to) => {
                finish(&mut knots, false);
                knots.push(corner(place(to)));
            }
            PathSegment::LineTo(to) => knots.push(corner(place(to))),
            PathSegment::QuadTo(bend, to) => {
                let (bend, to) = (place(bend), place(to));
                // Та же дуга, записанная двумя усами.
                let toward = |from: [f64; 2]| {
                    [0, 1].map(|axis| from[axis] + (bend[axis] - from[axis]) * 2.0 / 3.0)
                };
                if let Some(from) = knots.last().map(|knot| knot.at) {
                    curve(&mut knots, toward(from), toward(to), to);
                }
            }
            PathSegment::CubicTo(first, second, to) => {
                curve(&mut knots, place(first), place(second), place(to));
            }
            PathSegment::Close => finish(&mut knots, true),
        }
    }
    finish(&mut knots, false);
    tracks
}

fn corner(at: [f64; 2]) -> Knot {
    Knot {
        at,
        ..Knot::default()
    }
}

fn away(from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    [to[0] - from[0], to[1] - from[1]]
}

fn curve(knots: &mut Vec<Knot>, first: [f64; 2], second: [f64; 2], to: [f64; 2]) {
    if let Some(from) = knots.last_mut() {
        from.after = away(from.at, first);
    }
    knots.push(Knot {
        before: away(to, second),
        ..corner(to)
    });
}

/// Контур часто возвращают в начало и только потом замыкают: две точки на одном месте — одна.
fn join_ends(knots: &mut Vec<Knot>, same: f64) {
    let (Some(first), Some(last)) = (knots.first().copied(), knots.last().copied()) else {
        return;
    };
    let gap = away(first.at, last.at);
    if knots.len() > 2 && gap[0].hypot(gap[1]) <= same {
        knots[0].before = last.before;
        knots.pop();
    }
}
