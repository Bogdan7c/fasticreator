//! Фигура на полпути от одной к другой.
//!
//! Точки двух контуров находят друг друга сами: по доле пройденного пути, от такого начала, при котором им
//! идти ближе всего. Поэтому круг становится звездой прямо, а не выворачивается через себя. У лишнего
//! контура пары нет: он вырастает из своей середины или сжимается в неё.
use crate::{
    Figure,
    edges::{body, path_of, settled},
    fit::{Fit, middle_of},
    run::{Run, runs},
    track::{Knot, Track},
};
use kurbo::{BezPath, Point};

/// Ломаная отходит от настоящей кривой не дальше этого. Единица фигуры — пиксель проекта.
const CLOSE: f64 = 0.02;
/// Ближе этой доли пути точки считаются одной.
const SAME: f64 = 1e-9;

/// Фигура между `from` и `to`.
#[derive(Clone, Debug, PartialEq)]
pub struct Between {
    from: Figure,
    to: Figure,
    share: f64,
}

impl Between {
    /// `share` — пройденная доля пути. Пружина уводит её за единицу, и фигура проскакивает дальше второй.
    pub const fn new(from: Figure, to: Figure, share: f64) -> Self {
        Self { from, to, share }
    }

    /// Внутри незамкнутой линии ничего нет, и фигура остаётся линией, пока не замкнулась совсем.
    pub(crate) const fn is_open(&self) -> bool {
        self.from.is_open() || self.to.is_open()
    }

    pub(crate) fn path(&self, size: [f64; 2]) -> BezPath {
        // На краях фигуры настоящие, со своими кривыми.
        if self.share == 0.0 {
            return self.from.path(size);
        }
        if self.share == 1.0 {
            return self.to.path(size);
        }
        if let (Figure::Track(from), Figure::Track(to)) = (&self.from, &self.to)
            && let Some(track) = moved_knots(from, to, self.share)
        {
            return track.path();
        }
        if self.is_open() {
            let first = |figure: &Figure| runs(&figure.path(size), CLOSE).into_iter().next();
            let (Some(from), Some(to)) = (first(&self.from), first(&self.to)) else {
                return BezPath::new();
            };
            return line_through(&mixed(&from, &to, self.share));
        }
        let [from, to] = [&self.from, &self.to].map(|figure| islands(figure, size));
        let mut rings = Vec::new();
        for (from, to) in paired(&from, &to, |island| &island.shore) {
            let nothing = Island::default();
            let holes = [from, to].map(|island| &island.unwrap_or(&nothing).holes);
            rings.extend(between_rings(
                from.map(|island| &island.shore),
                to.map(|island| &island.shore),
                self.share,
            ));
            for (from, to) in paired(holes[0], holes[1], |hole| hole) {
                rings.extend(between_rings(from, to, self.share));
            }
        }
        path_of(&settled(&rings))
    }
}

/// У двух путей поровну точек: это один путь, который правили, и каждая точка идёт к самой себе.
fn moved_knots(from: &Track, to: &Track, share: f64) -> Option<Track> {
    let is_same = from.knots.len() == to.knots.len() && from.is_closed == to.is_closed;
    let blend = |from: [f64; 2], to: [f64; 2]| {
        [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * share)
    };
    let knots = from.knots.iter().zip(to.knots.iter());
    is_same.then(|| Track {
        knots: knots
            .map(|(from, to)| Knot {
                lifts: from.lifts,
                at: blend(from.at, to.at),
                before: blend(from.before, to.before),
                after: blend(from.after, to.after),
            })
            .collect(),
        is_closed: from.is_closed,
    })
}

/// Кусок фигуры: берег и дырки в нём. Берега обходят в одну сторону, дырки — в другую.
#[derive(Default)]
struct Island {
    shore: Run,
    holes: Vec<Run>,
}

fn ring(points: &[[f64; 2]]) -> Run {
    let points = points.iter().map(|[x, y]| Point::new(*x, *y));
    Run::new(points.collect(), true)
}

fn islands(figure: &Figure, size: [f64; 2]) -> Vec<Island> {
    let shapes = body(figure, size, CLOSE).into_iter();
    let islands = shapes.filter_map(|shape| {
        let mut rings = shape.iter().map(|points| ring(points));
        Some(Island {
            shore: rings.next()?,
            holes: rings.collect(),
        })
    });
    islands.collect()
}

/// Делит контуры на пары: сначала самые похожие местом и длиной. Лишние остаются без пары.
fn paired<'a, T>(
    from: &'a [T],
    to: &'a [T],
    shore: impl Fn(&T) -> &Run,
) -> Vec<(Option<&'a T>, Option<&'a T>)> {
    let mut links = Vec::new();
    for (one, own) in from.iter().enumerate() {
        for (two, other) in to.iter().enumerate() {
            let (own, other) = (shore(own), shore(other));
            let apart = middle_of(own).distance(middle_of(other));
            links.push((apart + (own.length() - other.length()).abs(), one, two));
        }
    }
    links.sort_by(|one, two| one.0.total_cmp(&two.0));
    let (mut left, mut right) = (vec![None; from.len()], vec![false; to.len()]);
    for (_, one, two) in links {
        if left[one].is_none() && !right[two] {
            (left[one], right[two]) = (Some(two), true);
        }
    }
    let known = left.iter().enumerate();
    let mut pairs: Vec<_> = known
        .map(|(one, two)| (Some(&from[one]), two.map(|two| &to[two])))
        .collect();
    let alone = right.iter().enumerate().filter(|(_, taken)| !**taken);
    pairs.extend(alone.map(|(two, _)| (None, Some(&to[two]))));
    pairs
}

fn between_rings(from: Option<&Run>, to: Option<&Run>, share: f64) -> Option<Vec<[f64; 2]>> {
    let grown = |run: &Run, share: f64| {
        let middle = middle_of(run);
        // Меньше точки контуру не стать: вывернуться наизнанку он не должен.
        let share = share.max(0.0);
        let points = run.points().iter();
        points
            .map(|point| middle + (*point - middle) * share)
            .collect()
    };
    let points: Vec<Point> = match (from, to) {
        (Some(from), Some(to)) => mixed(from, to, share),
        (Some(from), None) => grown(from, 1.0 - share),
        (None, Some(to)) => grown(to, share),
        (None, None) => return None,
    };
    Some(points.iter().map(|point| [point.x, point.y]).collect())
}

/// Ломаная между двумя. Точек в ней столько, сколько в обеих: ни один угол не теряется.
fn mixed(from: &Run, to: &Run, share: f64) -> Vec<Point> {
    // Начало выбирают замкнутому контуру, поэтому незамкнутый стоит первым.
    if from.is_closed && !to.is_closed {
        return mixed(to, from, 1.0 - share);
    }
    let fit = Fit::best(from, to);
    let own = shares(from);
    let theirs = shares(to).into_iter().map(|share| fit.back(share));
    let mut marks: Vec<f64> = own.into_iter().chain(theirs).collect();
    marks.sort_by(f64::total_cmp);
    marks.dedup_by(|next, last| *next - *last < SAME);
    let point = |mark: f64| {
        let from = from.at(mark * from.length());
        from + (to.at(fit.ahead(mark) * to.length()) - from) * share
    };
    marks.into_iter().map(point).collect()
}

/// Место каждой точки ломаной: доля её длины.
fn shares(run: &Run) -> Vec<f64> {
    let whole = run.length().max(f64::MIN_POSITIVE);
    run.marked().map(|(_, mark)| mark / whole).collect()
}

fn line_through(points: &[Point]) -> BezPath {
    let mut path = BezPath::new();
    for (index, point) in points.iter().enumerate() {
        if index == 0 {
            path.move_to(*point);
        } else {
            path.line_to(*point);
        }
    }
    path
}

#[cfg(test)]
#[path = "between_tests.rs"]
mod tests;
