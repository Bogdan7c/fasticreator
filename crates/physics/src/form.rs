//! Форма тела: из контура выходит всё, что нужно столкновениям.
use bytemuck::{Pod, Zeroable};
use essence::Mark;

type Point = [f32; 2];

/// Столько клеток в длинной стороне поля расстояний. Прямые края между клетками точны и так, а мелкие изгибы буквы
/// в двадцатую часть её высоты ещё видны.
const FIELD_SIDE: f32 = 96.0;
/// Клеток запаса вокруг формы: наклон поля снаружи меряют по соседним клеткам.
const FIELD_ROOM: f32 = 3.0;
/// Столько клеток поля ложится поперёк самой тонкой полоски: линия тоньше клетки в поле бы пропала, и сквозь неё всё бы
/// проходило.
const THIN_CELLS: f32 = 4.0;
/// Но вдоль полоски клеток не больше стольких, иначе поле волоска заняло бы всю память.
const LONGEST_FIELD: f32 = 2048.0;
/// Столько точек стоит на краю самой извилистой формы.
const MOST_POINTS: f32 = 40.0;
/// Поворот края резче этого — угол: на нём точка стоит обязательно, иначе тело стояло бы на скруглении.
const CORNER_DEGREES: f32 = 20.0;

/// Чем задана форма. Длины — в единицах расчёта.
#[derive(Clone, Debug, PartialEq)]
pub enum Outline {
    Rectangle {
        sides: Point,
    },
    Disc {
        radius: f32,
    },
    /// Замкнутые кольца; что внутри нечётного числа колец, то и есть тело, поэтому дырки получаются сами.
    Rings(Vec<Vec<Point>>),
}

/// Форма, готовая к столкновениям. Отсчитана от своего центра тяжести.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub(crate) kind: FormKind,
    pub(crate) points: Vec<Point>,
    pub(crate) segments: Vec<[f32; 4]>,
    pub(crate) radius: f32,
    /// Толщина точек края. У твёрдого тела точки лежат на самом краю, а узелок — весь из одной.
    pub(crate) skin: f32,
    pub(crate) area: f32,
    /// Момент инерции при плотности один.
    pub(crate) inertia: f32,
    middle: Point,
}

essence::essence! {
    struct Form { segments, radius, skin, area }
    apart {
        kind: "следует из сторон",
        points: "следуют из сторон",
        inertia: "следует из сторон",
        middle: "одну форму делят предметы, которые стоят по-разному: место помнит каждый сам",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FormKind {
    Field(Grid),
    Rectangle {
        half: Point,
    },
    Disc,
    /// Осколок: свои стороны он получит на карте, когда предмет разобьют. `first` — где они лежат.
    Shard {
        first: u32,
    },
}

/// Сетка поля расстояний.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grid {
    pub(crate) corner: Point,
    pub(crate) cell: f32,
    pub(crate) size: [u32; 2],
}

/// Форма в том виде, в каком её читает шейдер.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct FormRecord {
    kind: u32,
    points: u32,
    count: u32,
    field: u32,
    half: Point,
    radius: f32,
    cell: f32,
    size: [u32; 2],
    corner: Point,
    skin: f32,
    unused: f32,
}

impl Form {
    /// `None` — у контура нет площади: ни упасть, ни столкнуться такому нечем.
    pub fn new(outline: &Outline) -> Option<Self> {
        match outline {
            Outline::Rectangle {
                sides: [width, height],
            } => {
                let half = [width / 2.0, height / 2.0];
                let [x, y] = half;
                let ring = vec![[-x, -y], [x, -y], [x, y], [-x, y]];
                Self::of_rings(&[ring], Some(FormKind::Rectangle { half }))
            }
            Outline::Disc { radius } => {
                let turn = |number: u32| {
                    let angle = std::f32::consts::TAU * number as f32 / MOST_POINTS;
                    [angle.cos() * radius, angle.sin() * radius]
                };
                let ring = (0..MOST_POINTS as u32).map(turn).collect();
                Self::of_rings(&[ring], Some(FormKind::Disc))
            }
            Outline::Rings(rings) => Self::of_rings(rings, plain_rectangle(rings)),
        }
    }

    /// Один кадр силуэта. Отсчитан не от центра тяжести, а от начала координат контура: у всех кадров оно общее, и
    /// край между ними переходит сам в себя.
    pub fn of_silhouette(rings: &[Vec<Point>]) -> Option<Self> {
        let mut form = Self::of_rings(rings, None)?;
        let [x, y] = std::mem::take(&mut form.middle);
        let points = form.points.iter_mut();
        points.for_each(|point| *point = [point[0] + x, point[1] + y]);
        let far = form.points.iter().map(|[x, y]| x.hypot(*y));
        form.radius = far.fold(0.0, f32::max);
        for [ax, ay, bx, by] in &mut form.segments {
            (*ax, *ay, *bx, *by) = (*ax + x, *ay + y, *bx + x, *by + y);
        }
        if let FormKind::Field(grid) = &mut form.kind {
            grid.corner = [grid.corner[0] + x, grid.corner[1] + y];
        }
        Some(form)
    }

    /// Узелок: одна точка толщиной `radius`. Весит, сколько досталось от предмета, и не вертится.
    pub fn knot(radius: f32, mass: f32) -> Self {
        Self {
            kind: FormKind::Disc,
            points: vec![[0.0; 2]],
            segments: Vec::new(),
            radius,
            skin: radius,
            area: mass,
            inertia: f32::INFINITY,
            middle: [0.0; 2],
        }
    }

    /// Где в точках исходного контура лежит центр тяжести: вокруг него тело и вертится.
    pub const fn middle(&self) -> Point {
        self.middle
    }

    /// Самая дальняя от центра тяжести точка края.
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// Отпечаток формы.
    pub fn print(&self) -> u64 {
        let mut mark = Mark::default();
        mark.tell(self);
        mark.number()
    }

    /// Та же ли это форма. Одинаковые буквы стоят в разных местах строки, и последний знак у них не совпадает.
    pub fn is_like(&self, other: &Self) -> bool {
        const NEAR: f32 = 1e-4;
        let sides = |form: &Self| form.segments.iter().flatten().copied().collect::<Vec<_>>();
        std::mem::discriminant(&self.kind) == std::mem::discriminant(&other.kind)
            && self.segments.len() == other.segments.len()
            && (self.radius - other.radius).abs() < NEAR
            && sides(self)
                .iter()
                .zip(sides(other))
                .all(|(one, other)| (one - other).abs() < NEAR)
    }

    /// Лежит ли точка внутри контура. Отсчёт — от центра тяжести.
    pub fn holds(&self, [x, y]: Point) -> bool {
        let crossed = self.segments.iter().filter(|[ax, ay, bx, by]| {
            (*ay > y) != (*by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay)
        });
        crossed.count() % 2 == 1
    }

    /// Куда и сколько от точки внутри до ближайшего края. `None` — она снаружи.
    pub fn way_out(&self, [x, y]: Point) -> Option<Point> {
        if !self.holds([x, y]) {
            return None;
        }
        let ways = self.segments.iter().map(|[ax, ay, bx, by]| {
            let (along, away) = ([bx - ax, by - ay], [x - ax, y - ay]);
            let long = (along[0] * along[0] + along[1] * along[1]).max(f32::MIN_POSITIVE);
            let part = ((away[0] * along[0] + away[1] * along[1]) / long).clamp(0.0, 1.0);
            [along[0] * part - away[0], along[1] * part - away[1]]
        });
        ways.min_by(|one, other| one[0].hypot(one[1]).total_cmp(&other[0].hypot(other[1])))
    }

    pub const fn area(&self) -> f32 {
        self.area
    }

    fn of_rings(rings: &[Vec<Point>], kind: Option<FormKind>) -> Option<Self> {
        let is_sound = |ring: &&Vec<Point>| {
            ring.len() > 2 && ring.iter().flatten().all(|side| side.is_finite())
        };
        let rings: Vec<&Vec<Point>> = rings.iter().filter(is_sound).collect();
        let weights = Weights::of(&rings)?;
        let [x, y] = weights.middle;
        let rings: Vec<Vec<Point>> = rings
            .iter()
            .map(|ring| ring.iter().map(|at| [at[0] - x, at[1] - y]).collect())
            .collect();
        let far = rings.iter().flatten().map(|at| at[0].hypot(at[1]));
        let radius = far.fold(0.0, f32::max);
        let segments = rings.iter().flat_map(|ring| lines(ring));
        let segments: Vec<[f32; 4]> = segments.map(|([a, b], [c, d])| [a, b, c, d]).collect();
        Some(Self {
            kind: kind.unwrap_or_else(|| FormKind::Field(Grid::around(&rings))),
            points: edge_points(&rings),
            segments,
            radius,
            skin: 0.0,
            area: weights.area,
            inertia: weights.inertia,
            middle: weights.middle,
        })
    }

    pub(crate) fn record(&self, points: u32, field: u32) -> FormRecord {
        let grid = match self.kind {
            FormKind::Field(grid) => grid,
            FormKind::Rectangle { .. } | FormKind::Disc | FormKind::Shard { .. } => Grid::NONE,
        };
        FormRecord {
            kind: match self.kind {
                FormKind::Field(_) => 0,
                FormKind::Rectangle { .. } => 1,
                FormKind::Disc => 2,
                FormKind::Shard { .. } => 3,
            },
            points,
            count: self.points.len() as u32,
            field,
            half: match self.kind {
                FormKind::Rectangle { half } => half,
                FormKind::Field(_) | FormKind::Disc | FormKind::Shard { .. } => [0.0; 2],
            },
            radius: self.radius,
            cell: grid.cell,
            size: match self.kind {
                FormKind::Shard { first } => [first, 0],
                _ => grid.size,
            },
            corner: grid.corner,
            skin: self.skin,
            unused: 0.0,
        }
    }
}

/// Точек края у осколка и у того, что осталось от разбитого: место под них оставляют заранее. Те же числа —
/// `SHARD_POINTS` и `REST_POINTS` в `shatter.wgsl`.
const SHARD_POINTS: usize = 16;
const REST_POINTS: usize = 40;

impl Form {
    /// Форма, которую видеокарта заполнит сама. `first` — где лежат её стороны.
    pub(crate) fn shard(first: u32) -> Self {
        Self {
            kind: FormKind::Shard { first },
            points: vec![[0.0; 2]; SHARD_POINTS],
            segments: Vec::new(),
            radius: 0.0,
            skin: 0.0,
            area: 1.0,
            inertia: 1.0,
            middle: [0.0; 2],
        }
    }

    /// Место под то, что останется от целого: всегда поле, потому что в нём будет дыра.
    pub(crate) fn rest(&self) -> Self {
        let [low, high] = self.bounds();
        let corners = vec![low, [high[0], low[1]], high, [low[0], high[1]]];
        Self {
            kind: FormKind::Field(Grid::around(&[corners])),
            points: vec![[0.0; 2]; REST_POINTS],
            ..self.clone()
        }
    }

    /// Клеток в поле. `None` — форме оно не нужно.
    pub(crate) const fn field_size(&self) -> Option<[u32; 2]> {
        match self.kind {
            FormKind::Field(grid) => Some(grid.size),
            _ => None,
        }
    }

    /// Верхний левый и нижний правый угол, от центра тяжести.
    pub fn bounds(&self) -> [Point; 2] {
        let ends = self.segments.iter();
        let ends = ends.flat_map(|[ax, ay, bx, by]| [[*ax, *ay], [*bx, *by]]);
        ends.fold([[f32::MAX; 2], [f32::MIN; 2]], |[low, high], [x, y]| {
            [
                [low[0].min(x), low[1].min(y)],
                [high[0].max(x), high[1].max(y)],
            ]
        })
    }
}

impl Grid {
    /// Сетка формы, которой поле не нужно.
    const NONE: Self = Self {
        corner: [0.0; 2],
        cell: 1.0,
        size: [2; 2],
    };

    fn around(rings: &[Vec<Point>]) -> Self {
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for at in rings.iter().flatten() {
            for axis in 0..2 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis]);
            }
        }
        let sides = [high[0] - low[0], high[1] - low[1]];
        let (long, short) = (sides[0].max(sides[1]), sides[0].min(sides[1]));
        let usual = long / (FIELD_SIDE - 2.0 * FIELD_ROOM);
        let cell = usual.min((short / THIN_CELLS).max(long / LONGEST_FIELD));
        Self {
            corner: low.map(|side| side - cell * FIELD_ROOM),
            cell,
            size: sides.map(|side| (side / cell + 2.0 * FIELD_ROOM).ceil() as u32 + 1),
        }
    }

    pub(crate) const fn cells(self) -> u32 {
        self.size[0] * self.size[1]
    }
}

struct Weights {
    area: f32,
    middle: Point,
    inertia: f32,
}

impl Weights {
    fn of(rings: &[&Vec<Point>]) -> Option<Self> {
        let (mut area, mut first, mut second) = (0.0, [0.0; 2], 0.0);
        for (number, ring) in rings.iter().enumerate() {
            let others = rings.iter().enumerate();
            // Кольцо внутри нечётного числа других — дырка, как бы его ни обошли.
            let depth = others.filter(|(other, around)| *other != number && holds(around, ring[0]));
            let is_hole = depth.count() % 2 == 1;
            let (mut own_area, mut own_first, mut own_second) = (0.0, [0.0; 2], 0.0);
            for (a, b) in lines(ring) {
                let slice = f64::from(a[0]) * f64::from(b[1]) - f64::from(a[1]) * f64::from(b[0]);
                own_area += slice / 2.0;
                for axis in 0..2 {
                    own_first[axis] += slice * f64::from(a[axis] + b[axis]) / 6.0;
                }
                let spread = a[0] * a[0]
                    + a[0] * b[0]
                    + b[0] * b[0]
                    + a[1] * a[1]
                    + a[1] * b[1]
                    + b[1] * b[1];
                own_second += slice * f64::from(spread) / 12.0;
            }
            let sign = own_area.signum() * if is_hole { -1.0 } else { 1.0 };
            area += own_area * sign;
            second += own_second * sign;
            for axis in 0..2 {
                first[axis] += own_first[axis] * sign;
            }
        }
        /// Меньше этого — не тело, а точка: делить на такую массу нельзя.
        const LEAST: f64 = 1e-8;
        if area < LEAST {
            return None;
        }
        let middle: [f64; 2] = first.map(|side: f64| side / area);
        // Момент посчитан вокруг начала координат, а вертится тело вокруг своей середины.
        let inertia = second - area * (middle[0] * middle[0] + middle[1] * middle[1]);
        Some(Self {
            area: area as f32,
            middle: middle.map(|side| side as f32),
            inertia: inertia.max(area * LEAST) as f32,
        })
    }
}

fn lines(ring: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

/// Прямоугольник без наклона: его края известны точно, и поле ему не нужно, каким бы тонким он ни был.
fn plain_rectangle(rings: &[Vec<Point>]) -> Option<FormKind> {
    /// Насколько угол может отойти от своего места, доля стороны: обводка считается с округлением.
    const NEAR: f32 = 1e-4;
    let [ring] = rings else { return None };
    let [a, b, c, d]: [Point; 4] = ring.as_slice().try_into().ok()?;
    let half = [0, 1].map(|axis| (c[axis] - a[axis]).abs() / 2.0);
    let is_same = |one: Point, other: Point, axis: usize| {
        (one[axis] - other[axis]).abs() <= half[axis] * NEAR
    };
    // Обойти его могли и вправо, и вниз.
    let is_straight = [0, 1].into_iter().any(|axis| {
        let across = 1 - axis;
        is_same(a, b, axis) && is_same(b, c, across) && is_same(c, d, axis) && is_same(d, a, across)
    });
    is_straight.then_some(FormKind::Rectangle { half })
}

/// Лежит ли точка внутри кольца.
fn holds(ring: &[Point], [x, y]: Point) -> bool {
    let crossed = lines(ring).filter(|(a, b)| {
        (a[1] > y) != (b[1] > y) && x < a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1])
    });
    crossed.count() % 2 == 1
}

/// Поворачивает ли край в точке `at` так круто, что это угол.
fn is_corner(before: Point, at: Point, after: Point) -> bool {
    let (come, go) = (
        [at[0] - before[0], at[1] - before[1]],
        [after[0] - at[0], after[1] - at[1]],
    );
    let along = come[0] * go[0] + come[1] * go[1];
    let across = come[0] * go[1] - come[1] * go[0];
    across.atan2(along).abs().to_degrees() > CORNER_DEGREES
}

/// Точки края: все углы и столько промежуточных, чтобы тело не проваливалось между ними.
fn edge_points(rings: &[Vec<Point>]) -> Vec<Point> {
    let length = |a: Point, b: Point| (b[0] - a[0]).hypot(b[1] - a[1]);
    let whole: f32 = rings
        .iter()
        .flat_map(|ring| lines(ring))
        .map(|(a, b)| length(a, b))
        .sum();
    let step = whole / MOST_POINTS;
    let mut points = Vec::new();
    for ring in rings {
        let count = ring.len();
        // Сколько края пройдено после последней точки.
        let mut passed = step;
        for (number, at) in ring.iter().enumerate() {
            let before = ring[(number + count - 1) % count];
            let after = ring[(number + 1) % count];
            if passed >= step || is_corner(before, *at, after) {
                points.push(*at);
                passed = 0.0;
            }
            let long = length(*at, after);
            let mut along = step - passed;
            // У самого конца отрезка точку поставит следующий угол или следующий отрезок.
            while along < long - step / 4.0 {
                let share = along / long;
                points.push([
                    at[0] + (after[0] - at[0]) * share,
                    at[1] + (after[1] - at[1]) * share,
                ]);
                passed = -along;
                along += step;
            }
            passed += long;
        }
    }
    points
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn square(side: f32, [x, y]: Point) -> Vec<Point> {
        vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
    }

    #[test]
    fn a_ring_with_a_hole_weighs_less_and_turns_harder() {
        let whole = Form::new(&Outline::Rings(vec![square(4.0, [10.0, 0.0])])).unwrap();
        assert!((whole.area() - 16.0).abs() < 1e-3);
        assert_eq!(whole.middle(), [12.0, 2.0]);
        assert!((whole.inertia - 4.0_f32.powi(4) / 6.0).abs() < 0.01);
        // Как бы ни обошли дырку, она остаётся дыркой.
        for flip in [false, true] {
            let mut hole = square(2.0, [11.0, 1.0]);
            if flip {
                hole.reverse();
            }
            let ring = Form::new(&Outline::Rings(vec![square(4.0, [10.0, 0.0]), hole])).unwrap();
            assert!((ring.area() - 12.0).abs() < 1e-3);
            let expected = 4.0_f32.powi(4) / 6.0 - 2.0_f32.powi(4) / 6.0;
            assert!((ring.inertia - expected).abs() < 0.01);
        }
    }

    #[test]
    fn corners_always_get_a_point_and_the_edge_has_no_long_gaps() {
        let bar = Form::new(&Outline::Rectangle { sides: [10.0, 0.3] }).unwrap();
        for corner in [[-5.0, -0.15], [5.0, -0.15], [5.0, 0.15], [-5.0, 0.15]] {
            assert!(bar.points.contains(&corner), "{corner:?}");
        }
        let gaps = lines(&bar.points).map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1]));
        let longest = gaps.fold(0.0, f32::max);
        assert!(longest < 2.0 * 20.6 / MOST_POINTS, "{longest}");
        assert!(bar.points.len() as f32 <= MOST_POINTS * 1.3);
        let disc = Form::new(&Outline::Disc { radius: 2.0 }).unwrap();
        assert!((disc.area() - std::f32::consts::PI * 4.0).abs() < 0.1);
        assert!(disc.points.len() >= 32, "{}", disc.points.len());
    }

    /// Линия под титром тоньше сотой доли своей длины, и в поле она всё равно есть.
    #[test]
    fn a_thin_line_is_not_lost() {
        let sides = |[x, y]: Point| vec![[0.0, 0.0], [x, 0.0], [x, y], [0.0, y]];
        for ring in [sides([14.0, 0.02]), {
            let mut other_way = sides([0.02, 14.0]);
            other_way.reverse();
            other_way
        }] {
            let form = Form::new(&Outline::Rings(vec![ring])).unwrap();
            assert!(matches!(form.kind, FormKind::Rectangle { .. }));
        }
        let pointed = vec![
            [0.0, 0.0],
            [14.0, 0.0],
            [14.1, 0.03],
            [14.0, 0.06],
            [0.0, 0.06],
        ];
        let form = Form::new(&Outline::Rings(vec![pointed])).unwrap();
        let FormKind::Field(grid) = form.kind else {
            panic!("у заострённой линии нет поля")
        };
        assert!(
            grid.cell < 0.06 / 3.0 && grid.size[0] < 2100,
            "{:?}",
            grid.size
        );
        let tilted = vec![[0.0, 0.0], [4.0, 1.0], [3.0, 5.0], [-1.0, 4.0]];
        let form = Form::new(&Outline::Rings(vec![tilted])).unwrap();
        assert!(matches!(form.kind, FormKind::Field(_)));
    }

    #[test]
    fn a_line_and_a_broken_number_are_not_bodies() {
        let line = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
        assert_eq!(Form::new(&Outline::Rings(vec![line])), None);
        let broken = vec![[0.0, 0.0], [f32::NAN, 0.0], [2.0, 2.0]];
        assert_eq!(Form::new(&Outline::Rings(vec![broken])), None);
        assert_eq!(Form::new(&Outline::Rectangle { sides: [0.0, 5.0] }), None);
        assert_eq!(Form::new(&Outline::Rings(Vec::new())), None);
    }
}
