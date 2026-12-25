//! Ломаная вместо кривой: по ней легко отмерять расстояние — для пунктира, концов и прорисовки.
use kurbo::{BezPath, PathEl, Point, Vec2};

/// Ближе этого точки ломаной считаются одной.
const SAME: f64 = 1e-9;

/// Ломаная и расстояние от её начала до каждой точки.
#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    points: Vec<Point>,
    marks: Vec<f64>,
    pub(crate) is_closed: bool,
}

impl Run {
    pub(crate) fn new(points: Vec<Point>, is_closed: bool) -> Self {
        let mut run = Self {
            points: Vec::with_capacity(points.len() + 1),
            marks: Vec::with_capacity(points.len() + 1),
            is_closed,
        };
        let back = points.first().copied().filter(|_| is_closed);
        for point in points.into_iter().chain(back) {
            run.push(point);
        }
        run
    }

    fn push(&mut self, point: Point) {
        let mark = match (self.points.last(), self.marks.last()) {
            (Some(last), Some(mark)) => {
                let step = last.distance(point);
                if step < SAME {
                    return;
                }
                mark + step
            }
            _ => 0.0,
        };
        self.points.push(point);
        self.marks.push(mark);
    }

    pub(crate) fn length(&self) -> f64 {
        self.marks.last().copied().unwrap_or_default()
    }

    pub(crate) fn points(&self) -> &[Point] {
        &self.points
    }

    /// Точки вместе с их расстоянием от начала.
    pub(crate) fn marked(&self) -> impl Iterator<Item = (Point, f64)> {
        self.points.iter().copied().zip(self.marks.iter().copied())
    }

    /// Точка в `distance` от начала. За краями — сам край.
    pub(crate) fn at(&self, distance: f64) -> Point {
        let next = self.marks.partition_point(|mark| *mark < distance);
        match (next.checked_sub(1), self.points.get(next)) {
            (Some(before), Some(after)) => {
                let (start, end) = (self.marks[before], self.marks[next]);
                self.points[before].lerp(*after, (distance - start) / (end - start))
            }
            (None, Some(first)) => *first,
            (_, None) => self.points.last().copied().unwrap_or_default(),
        }
    }

    /// Кусок от одного расстояния до другого. Замкнутая ломаная размыкается; расстояния остаются
    /// отсчитанными от прежнего начала.
    pub(crate) fn cut(&self, from: f64, to: f64) -> Self {
        let (from, to) = (from.max(0.0), to.min(self.length()));
        let mut cut = Self {
            points: vec![self.at(from)],
            marks: vec![from],
            is_closed: false,
        };
        for (point, mark) in self.marked() {
            if mark > from && mark < to {
                cut.push(point);
            }
        }
        cut.push(self.at(to));
        cut
    }

    /// Та же ломаная, у которой в названных местах точно есть точка.
    pub(crate) fn split_at(&self, distances: &[f64]) -> Self {
        let mut marked: Vec<(Point, f64)> = self.marked().collect();
        for distance in distances {
            let next = marked.partition_point(|(_, mark)| mark < distance);
            let is_inside = next > 0 && next < marked.len();
            if is_inside && marked[next].1 - distance > SAME {
                marked.insert(next, (self.at(*distance), *distance));
            }
        }
        let (points, marks) = marked.into_iter().unzip();
        Self {
            points,
            marks,
            is_closed: self.is_closed,
        }
    }

    pub(crate) fn path(&self) -> BezPath {
        let mut path = BezPath::new();
        for (index, point) in self.points.iter().enumerate() {
            if index == 0 {
                path.move_to(*point);
            } else if self.is_closed && index + 1 == self.points.len() {
                path.close_path();
            } else {
                path.line_to(*point);
            }
        }
        path
    }

    /// Поперечина в точке: единичная, а на повороте чуть длиннее, чтобы край ленты остался ровным.
    pub(crate) fn normal(&self, index: usize) -> Vec2 {
        /// Круче поворота, где поперечина вдвое длиннее, угол закрывает уже не лента, а круг.
        const LONGEST: f64 = 2.0;
        let toward = |from: usize, to: usize| {
            let way = *self.points.get(to)? - *self.points.get(from)?;
            Some(way.normalize())
        };
        let before = index.checked_sub(1).and_then(|from| toward(from, index));
        let after = toward(index, index + 1);
        let (one, other) = match (before, after) {
            (Some(one), Some(other)) => (one, other),
            (Some(only), None) | (None, Some(only)) => (only, only),
            (None, None) => return Vec2::ZERO,
        };
        let side = |way: Vec2| Vec2::new(-way.y, way.x);
        let sum = side(one) + side(other);
        let half = sum.hypot2() / 2.0;
        if half < 1.0 / LONGEST {
            return side(one);
        }
        sum / half
    }

    /// Поворачивает ли ломаная в этой точке так круто, что лента по бокам разойдётся.
    pub(crate) fn turns_sharply(&self, index: usize) -> bool {
        /// Косинус тридцати градусов: у плавной кривой шаги много мельче.
        const SHARP: f64 = 0.866;
        let (Some(before), Some(after)) = (index.checked_sub(1), self.points.get(index + 1)) else {
            return false;
        };
        let here = self.points[index];
        let one = (here - self.points[before]).normalize();
        let other = (*after - here).normalize();
        one.dot(other) < SHARP
    }
}

/// Все ломаные пути.
pub(crate) fn runs(path: &BezPath, tolerance: f64) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    let mut finish = |points: &mut Vec<Point>, is_closed| {
        let points = std::mem::take(points);
        if points.len() > 1 {
            runs.push(Run::new(points, is_closed));
        }
    };
    kurbo::flatten(path, tolerance, |element| match element {
        PathEl::MoveTo(point) => {
            finish(&mut points, false);
            points.push(point);
        }
        PathEl::LineTo(point) => points.push(point),
        PathEl::ClosePath => finish(&mut points, true),
        // Ломаная уже без кривых.
        PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
    });
    finish(&mut points, false);
    runs
}
