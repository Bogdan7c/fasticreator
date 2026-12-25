//! Контур каждой фигуры по её числам.
use crate::{
    between::Between,
    edges::{joined, path_of},
    outlines::Outlines,
    run::{Run, runs},
    track::Track,
};
use kurbo::{Arc, BezPath, Ellipse, Point, Shape as _, Vec2};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Насколько кривая может отойти от настоящей дуги: доля единицы, глазу её не видно.
const PRECISION: f64 = 0.01;
/// Короче этой стороны фигуры нет.
const SMALLEST: f64 = 1e-3;
/// Меньше этого угла от круга ничего не остаётся.
const SMALLEST_SWEEP: f64 = 1e-3;

/// Вид фигуры и его собственные числа. Размер у всех общий и хранится отдельно.
#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    Rectangle {
        /// Радиусы углов по кругу от левого верхнего.
        corners: [f64; 4],
    },
    /// Круг, кольцо или их кусок.
    Ellipse {
        /// Доля радиуса, которую занимает дырка, от нуля до единицы.
        hole: f64,
        /// Откуда начинается кусок: ноль — сверху, дальше по часовой стрелке.
        start_degrees: f64,
        /// Сколько от круга осталось; 360 — он целый.
        sweep_degrees: f64,
    },
    Polygon {
        sides: u32,
        rounding: f64,
    },
    Star {
        tips: u32,
        /// Где стоят впадины: доля пути от середины до лучей.
        waist: f64,
        /// Скругление лучей и впадин.
        tip_rounding: f64,
        notch_rounding: f64,
    },
    /// Прямоугольник с хвостом.
    Callout {
        rounding: f64,
        /// Куда показывает хвост, от середины фигуры.
        tail: [f64; 2],
        tail_width: f64,
    },
    /// Линия или контур по точкам. Размер им не нужен: точки уже стоят на своих местах.
    Track(Track),
    /// Готовые контуры из файла, растянутые до размера фигуры.
    Outlines(Outlines),
    /// Фигура на пути от одной к другой.
    Between(Box<Between>),
}

impl Figure {
    /// Незамкнутая линия: внутри у неё ничего нет.
    pub(crate) const fn is_open(&self) -> bool {
        match self {
            Self::Track(track) => !track.is_closed,
            Self::Between(between) => between.is_open(),
            _ => false,
        }
    }

    /// Прямоугольник, в котором лежит фигура: левый верхний и правый нижний углы. `None` — смотреть не
    /// на что.
    pub fn bounds(&self, size: [f64; 2]) -> Option<[[f64; 2]; 2]> {
        let path = self.path(size);
        if path.elements().is_empty() || !path.is_finite() {
            return None;
        }
        let bounds = path.bounding_box();
        Some([[bounds.x0, bounds.y0], [bounds.x1, bounds.y1]])
    }

    /// Ломаная, которая отходит от линии или пути не дальше `tolerance`. Своего размера у них нет.
    pub fn polyline(&self, tolerance: f64) -> Vec<[f64; 2]> {
        let runs = runs(&self.path([0.0; 2]), tolerance);
        let points = runs.iter().flat_map(Run::points);
        points.map(|point| [point.x, point.y]).collect()
    }

    /// Контур фигуры размером `size`. Пустой, если смотреть не на что.
    pub(crate) fn path(&self, [width, height]: [f64; 2]) -> BezPath {
        if let Self::Track(track) = self {
            return track.path();
        }
        if let Self::Outlines(outlines) = self {
            let mut path = BezPath::new();
            outlines
                .paths([width, height])
                .for_each(|(piece, _)| path.extend(piece));
            return path;
        }
        if let Self::Between(between) = self {
            return between.path([width, height]);
        }
        if !(width >= SMALLEST && height >= SMALLEST) {
            return BezPath::new();
        }
        let half = Vec2::new(width / 2.0, height / 2.0);
        match *self {
            // Эти пути отданы выше: у них нет своих чисел, от которых всё считается.
            Self::Track(_) | Self::Outlines(_) | Self::Between(_) => BezPath::new(),
            Self::Rectangle { corners } => rectangle(half, corners),
            Self::Ellipse {
                hole,
                start_degrees,
                sweep_degrees,
            } => ellipse(half, hole.clamp(0.0, 1.0), start_degrees, sweep_degrees),
            Self::Polygon { sides, rounding } => {
                let points = on_circle(half, sides.max(3), |_| 1.0);
                rounded(&points, |_| rounding)
            }
            Self::Star {
                tips,
                waist,
                tip_rounding,
                notch_rounding,
            } => {
                let is_tip = |index: usize| index.is_multiple_of(2);
                let waist = waist.clamp(0.0, 1.0);
                let reach = |index| if is_tip(index) { 1.0 } else { waist };
                let points = on_circle(half, tips.max(3) * 2, reach);
                rounded(&points, |index| {
                    if is_tip(index) {
                        tip_rounding
                    } else {
                        notch_rounding
                    }
                })
            }
            Self::Callout {
                rounding,
                tail,
                tail_width,
            } => callout(half, rounding, Point::new(tail[0], tail[1]), tail_width),
        }
    }
}

fn rectangle(half: Vec2, corners: [f64; 4]) -> BezPath {
    let points = [
        Point::new(-half.x, -half.y),
        Point::new(half.x, -half.y),
        Point::new(half.x, half.y),
        Point::new(-half.x, half.y),
    ];
    let wanted = corners.map(|radius| radius.max(0.0));
    // Два соседних угла делят одну сторону. Не помещаются — уменьшаются все сразу, и форма остаётся
    // той же.
    let sides = [half.x, half.y, half.x, half.y].map(|half| half * 2.0);
    let fit = (0..4)
        .map(|side| sides[side] / (wanted[side] + wanted[(side + 1) % 4]).max(f64::MIN_POSITIVE))
        .fold(1.0, f64::min);
    let mut path = BezPath::new();
    for (index, corner) in points.into_iter().enumerate() {
        let radius = wanted[index] * fit;
        // Угол по кругу: дуга начинается на прошлой стороне и кончается на следующей.
        let from = PI + FRAC_PI_2 * index as f64;
        let inward = Vec2::from_angle(from) + Vec2::from_angle(from + FRAC_PI_2);
        let center = corner - inward * radius;
        put_arc(
            &mut path,
            center,
            Vec2::new(radius, radius),
            from,
            FRAC_PI_2,
        );
    }
    path.close_path();
    path
}

/// Продолжает контур дугой. Дуга нулевого радиуса — просто угол.
fn put_arc(path: &mut BezPath, center: Point, radii: Vec2, from: f64, sweep: f64) {
    let arc = Arc::new(center, radii, from, sweep, 0.0);
    let start = center + Vec2::new(radii.x * from.cos(), radii.y * from.sin());
    if path.elements().is_empty() {
        path.move_to(start);
    } else {
        path.line_to(start);
    }
    if radii.x > 0.0 && radii.y > 0.0 {
        path.extend(arc.append_iter(PRECISION));
    }
}

fn ellipse(half: Vec2, hole: f64, start_degrees: f64, sweep_degrees: f64) -> BezPath {
    let sweep = sweep_degrees.to_radians().clamp(-TAU, TAU);
    if sweep.abs() < SMALLEST_SWEEP || hole >= 1.0 {
        return BezPath::new();
    }
    let inner = half * hole;
    if sweep.abs() >= TAU - SMALLEST_SWEEP {
        let ring = |radii: Vec2| Ellipse::new(Point::ZERO, radii, 0.0).to_path(PRECISION);
        let mut path = ring(half);
        if hole > 0.0 {
            // Дырка идёт в обратную сторону: так её видит любое правило заливки.
            path.extend(ring(inner).reverse_subpaths());
        }
        return path;
    }
    let from = start_degrees.to_radians() - FRAC_PI_2;
    let mut path = BezPath::new();
    put_arc(&mut path, Point::ZERO, half, from, sweep);
    // Без дырки кусок сходится в середину: дуга нулевого радиуса и есть эта точка.
    put_arc(&mut path, Point::ZERO, inner, from + sweep, -sweep);
    path.close_path();
    path
}

/// Точки по кругу, первая сверху. `reach` — доля радиуса, на которой стоит точка.
fn on_circle(half: Vec2, count: u32, reach: impl Fn(usize) -> f64) -> Vec<Point> {
    (0..count)
        .map(|index| {
            let angle = TAU * f64::from(index) / f64::from(count) - FRAC_PI_2;
            let reach = reach(index as usize);
            Point::new(half.x * angle.cos() * reach, half.y * angle.sin() * reach)
        })
        .collect()
}

/// Ломаная, у которой вместо каждого угла дуга своего радиуса.
fn rounded(points: &[Point], radius: impl Fn(usize) -> f64) -> BezPath {
    let count = points.len();
    let mut path = BezPath::new();
    for (index, corner) in points.iter().enumerate() {
        let before = points[(index + count - 1) % count] - *corner;
        let after = points[(index + 1) % count] - *corner;
        for element in rounded_corner(*corner, before, after, radius(index)) {
            match element {
                Turn::Straight(point) if path.elements().is_empty() => path.move_to(point),
                Turn::Straight(point) => path.line_to(point),
                Turn::Arc(arc) => path.extend(arc.append_iter(PRECISION)),
            }
        }
    }
    path.close_path();
    path
}

enum Turn {
    Straight(Point),
    Arc(Arc),
}

/// Угол между сторонами `before` и `after`, идущими от вершины. Дуга касается обеих сторон и
/// занимает не больше половины каждой: вторая половина нужна соседнему углу.
fn rounded_corner(corner: Point, before: Vec2, after: Vec2, radius: f64) -> Vec<Turn> {
    let lengths = (before.hypot(), after.hypot());
    let shortest = lengths.0.min(lengths.1);
    let sharp = vec![Turn::Straight(corner)];
    if radius <= 0.0 || shortest <= SMALLEST {
        return sharp;
    }
    let (before, after) = (before / lengths.0, after / lengths.1);
    let half_angle = before.dot(after).clamp(-1.0, 1.0).acos() / 2.0;
    let slope = half_angle.tan();
    // Сторона, которая идёт прямо или возвращается по себе, угла не даёт.
    if !(1e-6..1e6).contains(&slope) {
        return sharp;
    }
    let touch = (radius / slope).min(shortest / 2.0);
    let radius = touch * slope;
    let start = corner + before * touch;
    let end = corner + after * touch;
    let middle = (before + after).normalize();
    let center = corner + middle * (radius / half_angle.sin());
    let from = (start - center).atan2();
    let to = (end - center).atan2();
    let sweep = (to - from + PI).rem_euclid(TAU) - PI;
    let arc = Arc::new(center, Vec2::new(radius, radius), from, sweep, 0.0);
    vec![Turn::Straight(start), Turn::Arc(arc)]
}

/// Прямоугольник вместе с хвостом. Хвост растёт из ближайшего к цели места, а внутри
/// прямоугольника его не видно.
fn callout(half: Vec2, rounding: f64, tail: Point, tail_width: f64) -> BezPath {
    let body = rectangle(half, [rounding; 4]);
    let is_inside = tail.x.abs() <= half.x && tail.y.abs() <= half.y;
    if is_inside || tail_width <= 0.0 {
        return body;
    }
    let foot = tail_width.min(half.x.min(half.y) * 2.0) / 2.0;
    let inset = foot.max(rounding.clamp(0.0, half.x.min(half.y)));
    let room = Vec2::new((half.x - inset).max(0.0), (half.y - inset).max(0.0));
    let root = Point::new(tail.x.clamp(-room.x, room.x), tail.y.clamp(-room.y, room.y));
    let side = (tail - root).normalize().turn_90() * foot;
    let mut spike = BezPath::new();
    spike.move_to(root + side);
    spike.line_to(tail);
    spike.line_to(root - side);
    spike.close_path();
    if !(body.is_finite() && spike.is_finite()) {
        return BezPath::new();
    }
    // Без общего контура обводка прошла бы и поперёк хвоста.
    path_of(&joined(&body, &spike))
}
