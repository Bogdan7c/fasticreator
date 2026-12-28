//! Сетка узелков под гибкой картинкой: какие узелки лежат в самом предмете, какой они толщины и куда идёт край,
//! когда предмет надувают.
//!
//! Сетка ровная и накрывает картинку вместе с запасом. Физика водит только узелки внутри контура: каждый — круг,
//! который достаёт до ближайшего края, и вместе они повторяют форму. Остальные места сетки своей жизни не имеют: они
//! продолжают ближайшие узелки по прямой ([`Cover`]), и край картинки ложится ровно туда, где тело касается пола.

use super::films::Rings;
use media_engine::timeline::Beyond;

type Point = [f32; 2];

/// Клеток в длинной стороне обычной фигуры: меньше — мягкое гнётся грубо, больше — дольше считать.
const USUAL_CELLS: f32 = 7.0;
/// У тонких букв клетка мельче, но не мельче этой доли длинной стороны.
const MOST_CELLS: f32 = 16.0;
/// Клетка не больше самого толстого места, иначе внутри штриха не окажется ни одного узелка.
const CELL_OF_DEPTH: f32 = 1.1;
/// Точек в стороне, по которым ищут самое толстое место.
const DEPTH_LOOKS: usize = 28;
/// Насколько край отходит у надутого на сто процентов, доля самого толстого места.
const PUFF: f32 = 0.7;
/// Узелков в полотнище ткани и клеток в его короткой стороне не меньше.
const CLOTH_KNOTS: f32 = 480.0;
const LEAST_CLOTH_CELLS: f32 = 6.0;

/// Прямоугольник картинки: левый верхний и правый нижний углы.
pub(super) type Window = [Point; 2];

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Lattice {
    pub(super) columns: usize,
    pub(super) window: Window,
    pub(super) nodes: Vec<Node>,
    /// Во сколько раз в среднем вырастает надутое на сто процентов: соседние узелки расходятся настолько же.
    pub(super) growth: f32,
    /// Длинная сторона самого предмета.
    pub(super) long: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Node {
    /// Где узелок на картинке, от середины клипа.
    pub(super) spot: Point,
    /// Толщина. `None` — место снаружи предмета: узелка здесь нет.
    pub(super) radius: Option<f32>,
    /// Куда уходит, когда предмет надут.
    pub(super) puff: Point,
}

/// Как по узелкам предмета узнать места всей сетки.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Cover {
    /// Для каждого места сетки — номер его узелка.
    knots: Vec<Option<usize>>,
    /// Места без узелков по порядку: каждое стоит на тех, что уже известны.
    beyond: Vec<Beyond>,
}

impl Cover {
    /// Номер узелка каждого места.
    pub(super) fn knots(&self) -> impl Iterator<Item = Option<usize>> {
        self.knots.iter().copied()
    }

    pub(super) fn beyond(&self) -> impl Iterator<Item = Beyond> {
        self.beyond.iter().cloned()
    }
}

/// Ближайшее место края.
struct Nearest {
    far: f32,
    /// От точки к краю, единичной длины.
    toward: Point,
    /// Поперёк самого края, в одну из сторон.
    side: Point,
}

/// Контур, который умеет отвечать, где у него край.
struct Contour<'a>(&'a Rings);

impl Contour<'_> {
    fn sides(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.0.iter().flat_map(|ring| {
            let next = ring.iter().cycle().skip(1);
            ring.iter().copied().zip(next.copied())
        })
    }

    fn holds(&self, [x, y]: Point) -> bool {
        let crossed = self.sides().filter(|(a, b)| {
            (a[1] > y) != (b[1] > y) && x < a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1])
        });
        crossed.count() % 2 == 1
    }

    fn nearest(&self, at: Point) -> Nearest {
        let mut best = Nearest {
            far: f32::MAX,
            toward: [0.0; 2],
            side: [0.0; 2],
        };
        for (a, b) in self.sides() {
            let way = [b[0] - a[0], b[1] - a[1]];
            let long = way[0] * way[0] + way[1] * way[1];
            let along = (at[0] - a[0]) * way[0] + (at[1] - a[1]) * way[1];
            let part = if long > 0.0 {
                (along / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let gap = [a[0] + way[0] * part - at[0], a[1] + way[1] * part - at[1]];
            let far = gap[0].hypot(gap[1]);
            if far < best.far {
                best = Nearest {
                    far,
                    toward: gap.map(|side| side / far.max(f32::MIN_POSITIVE)),
                    side: [way[1], -way[0]].map(|side| side / long.sqrt().max(f32::MIN_POSITIVE)),
                };
            }
        }
        best
    }

    /// Куда от точки наружу. На самом крае направление к нему ничего не значит: там смотрят, с какой стороны пусто.
    fn outwards(&self, at: Point, nearest: &Nearest, close: f32) -> Point {
        if nearest.far > close {
            let sign = if self.holds(at) { 1.0 } else { -1.0 };
            return nearest.toward.map(|side| side * sign);
        }
        let beside = [0, 1].map(|axis| at[axis] + nearest.side[axis] * close * 2.0);
        let sign = if self.holds(beside) { -1.0 } else { 1.0 };
        nearest.side.map(|side| side * sign)
    }

    fn bounds(&self) -> Option<Window> {
        let mut points = self.0.iter().flatten();
        let first = *points.next()?;
        let around = points.fold([first; 2], |[low, high], at| {
            [
                [low[0].min(at[0]), low[1].min(at[1])],
                [high[0].max(at[0]), high[1].max(at[1])],
            ]
        });
        Some(around)
    }

    /// Самое толстое место: где оно и далеко ли от него край.
    fn deepest(&self, [low, high]: Window) -> (Point, f32) {
        let place = |axis: usize, number: usize| {
            low[axis] + (high[axis] - low[axis]) * (number as f32 + 0.5) / DEPTH_LOOKS as f32
        };
        let looks = (0..DEPTH_LOOKS * DEPTH_LOOKS).map(|number| {
            [
                place(0, number % DEPTH_LOOKS),
                place(1, number / DEPTH_LOOKS),
            ]
        });
        let inside = looks.filter(|at| self.holds(*at));
        let measured = inside.map(|at| (at, self.nearest(at).far));
        let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
        measured
            .max_by(|(_, one), (_, other)| one.total_cmp(other))
            .unwrap_or((middle, 0.0))
    }
}

/// Стороны прямоугольника.
fn sides([low, high]: Window) -> Point {
    [high[0] - low[0], high[1] - low[1]]
}

impl Lattice {
    /// Сетка мягкого предмета с контуром `rings`. Картинка бывает больше контура: тень, свечение, обводка — и сетка
    /// накрывает её до `picture`. `None` — контур пуст.
    pub(super) fn of_shape(rings: &Rings, picture: Option<Window>) -> Option<Self> {
        let contour = Contour(rings);
        let bounds = contour.bounds()?;
        let [wide, tall] = sides(bounds);
        let long = wide.max(tall);
        if !(long.is_finite() && long > 0.0) {
            return None;
        }
        let (thickest, deep) = contour.deepest(bounds);
        let cell = (long / USUAL_CELLS)
            .min(deep * CELL_OF_DEPTH)
            .max(long / MOST_CELLS);
        let window = window_around(bounds, cell, picture);
        let mut lattice = Self::even(window, cell);
        let reach = deep * PUFF;
        for node in &mut lattice.nodes {
            let nearest = contour.nearest(node.spot);
            let is_inside = contour.holds(node.spot);
            node.radius = is_inside.then(|| nearest.far.min(cell * 0.8));
            // В самой середине толщины идти некуда.
            let share = if is_inside {
                1.0 - (nearest.far / deep.max(1e-3)).min(1.0)
            } else {
                1.0
            };
            let out = contour.outwards(node.spot, &nearest, cell * 0.05);
            node.puff = out.map(|side| side * reach * share);
        }
        if lattice.nodes.iter().all(|node| node.radius.is_none()) {
            // Предмет тоньше клетки: пусть держится за то, что есть.
            lattice.thicken_near(thickest, deep.max(cell * 0.3));
        }
        lattice.long = long;
        lattice.growth = 1.0 + 2.0 * reach / ((wide + tall) / 2.0);
        Some(lattice)
    }

    /// Полотнище во всю картинку.
    pub(super) fn of_cloth(window: Window) -> Option<Self> {
        let [wide, tall] = sides(window);
        if !(wide > 0.0 && tall > 0.0 && wide.is_finite() && tall.is_finite()) {
            return None;
        }
        let cell = (wide * tall / CLOTH_KNOTS)
            .sqrt()
            .min(wide.min(tall) / LEAST_CLOTH_CELLS)
            // Лента длиннее своей ширины в двадцать раз иначе набрала бы тысячи узелков.
            .max(wide.max(tall) / 80.0);
        let mut lattice = Self::even(window, cell);
        for node in &mut lattice.nodes {
            node.radius = Some(cell * 0.35);
        }
        Some(lattice)
    }

    /// Места, в которых стоят настоящие узелки.
    pub(super) fn inside(&self) -> Vec<usize> {
        let nodes = self.nodes.iter().enumerate();
        let inside = nodes.filter(|(_, node)| node.radius.is_some());
        inside.map(|(place, _)| place).collect()
    }

    pub(super) fn cover(&self) -> Cover {
        let mut knots = vec![None; self.nodes.len()];
        for (knot, place) in self.inside().into_iter().enumerate() {
            knots[place] = Some(knot);
        }
        let mut is_known: Vec<bool> = knots.iter().map(Option::is_some).collect();
        let mut beyond = Vec::new();
        loop {
            // Слой за слоем наружу: место узнают, когда рядом есть хоть одно известное.
            let layer: Vec<Beyond> = (0..self.nodes.len())
                .filter(|place| !is_known[*place])
                .filter_map(|place| {
                    let supports = self.supports(place, &is_known);
                    (!supports.is_empty()).then_some(Beyond { place, supports })
                })
                .collect();
            if layer.is_empty() {
                return Cover { knots, beyond };
            }
            for own in &layer {
                is_known[own.place] = true;
            }
            beyond.extend(layer);
        }
    }

    /// Соседи, на которые место опирается. Те, что продолжаются прямой, важнее: остальные берут, только если таких нет.
    fn supports(&self, place: usize, is_known: &[bool]) -> Vec<(usize, Option<usize>)> {
        let (columns, rows) = (self.columns as i32, self.rows() as i32);
        let (column, row) = (place as i32 % columns, place as i32 / columns);
        let known = |column: i32, row: i32| {
            let is_there = (0..columns).contains(&column) && (0..rows).contains(&row);
            let place = (row * columns + column) as usize;
            (is_there && is_known[place]).then_some(place)
        };
        let ways = (-1..=1).flat_map(|x| (-1..=1).map(move |y| (x, y)));
        let supports = ways.filter_map(|(x, y)| {
            let beside = known(column + x, row + y)?;
            Some((beside, known(column + 2 * x, row + 2 * y)))
        });
        let supports: Vec<_> = supports.collect();
        let straight = supports.iter().filter(|(_, behind)| behind.is_some());
        let straight: Vec<_> = straight.copied().collect();
        if straight.is_empty() {
            supports
        } else {
            straight
        }
    }

    pub(super) fn rows(&self) -> usize {
        self.nodes.len() / self.columns
    }

    fn even(window: Window, cell: f32) -> Self {
        let cells = sides(window).map(|side| (side / cell).ceil().max(1.0) as usize);
        let [columns, rows] = cells.map(|count| count + 1);
        let place = |axis: usize, number: usize| {
            let part = number as f32 / cells[axis] as f32;
            window[0][axis] + sides(window)[axis] * part
        };
        let nodes = (0..rows * columns).map(|number| Node {
            spot: [place(0, number % columns), place(1, number / columns)],
            radius: None,
            puff: [0.0; 2],
        });
        Self {
            columns,
            window,
            nodes: nodes.collect(),
            growth: 1.0,
            long: 0.0,
        }
    }

    fn thicken_near(&mut self, at: Point, radius: f32) {
        let far = |node: &Node| (node.spot[0] - at[0]).hypot(node.spot[1] - at[1]);
        let nearest = self
            .nodes
            .iter_mut()
            .min_by(|one, other| far(one).total_cmp(&far(other)));
        if let Some(node) = nearest {
            node.radius = Some(radius);
        }
    }
}

/// Контур с запасом в клетку, а если картинка шире — вся картинка.
fn window_around([low, high]: Window, cell: f32, picture: Option<Window>) -> Window {
    let own = [low.map(|side| side - cell), high.map(|side| side + cell)];
    let Some([from, to]) = picture else {
        return own;
    };
    [
        [own[0][0].min(from[0]), own[0][1].min(from[1])],
        [own[1][0].max(to[0]), own[1][1].max(to[1])],
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn square(from: f32, to: f32) -> Vec<Point> {
        vec![[from, from], [to, from], [to, to], [from, to]]
    }

    /// Рамка с дыркой: в дырке узелки есть, но ни с чем не сталкиваются.
    #[test]
    fn only_knots_inside_the_outline_touch_others() {
        let ring = vec![square(-100.0, 100.0), square(-50.0, 50.0)];
        let lattice = Lattice::of_shape(&ring, None).unwrap();
        let mut inside = 0;
        for node in &lattice.nodes {
            let far = node.spot[0].abs().max(node.spot[1].abs());
            let hole = node.spot.map(|side| (side.abs() - 50.0).max(0.0));
            assert_eq!(
                node.radius.is_some(),
                (50.0..100.0).contains(&far),
                "{node:?}"
            );
            if let Some(radius) = node.radius {
                assert!(far + radius < 100.1, "{node:?}");
                assert!(hole[0].hypot(hole[1]) > radius - 0.1, "{node:?}");
                inside += 1;
            }
        }
        assert!(inside > 20, "{inside}");
        assert!(lattice.window[0][0] < -100.0 && lattice.window[1][1] > 100.0);
    }

    /// Надутое растёт наружу со всех сторон, а его тонкий предмет не остаётся без узелков.
    #[test]
    fn puffed_edges_go_outwards_and_thin_things_keep_a_knot() {
        let lattice = Lattice::of_shape(&vec![square(-100.0, 100.0)], None).unwrap();
        for node in &lattice.nodes {
            let out = node.spot[0] * node.puff[0] + node.spot[1] * node.puff[1];
            assert!(out > -1e-3, "{node:?}");
        }
        assert!(lattice.growth > 1.3);
        let needle = vec![vec![[0.0, 0.0], [300.0, 0.0], [300.0, 1.0], [0.0, 1.0]]];
        let needle = Lattice::of_shape(&needle, None).unwrap();
        assert!(needle.nodes.iter().any(|node| node.radius.is_some()));
        assert!(needle.nodes.len() < 200);
    }

    #[test]
    fn cloth_covers_the_whole_picture_evenly() {
        let window = [[-400.0, -100.0], [400.0, 100.0]];
        let lattice = Lattice::of_cloth(window).unwrap();
        assert!(
            (300..700).contains(&lattice.nodes.len()),
            "{}",
            lattice.nodes.len()
        );
        assert_eq!(lattice.nodes[0].spot, window[0]);
        assert_eq!(lattice.nodes.last().unwrap().spot, window[1]);
        assert!(lattice.nodes.iter().all(|node| node.radius.is_some()));
        assert!(Lattice::of_cloth([[0.0; 2]; 2]).is_none());
        let ribbon = Lattice::of_cloth([[0.0, 0.0], [4000.0, 20.0]]).unwrap();
        assert!(ribbon.nodes.len() < 700);
    }
}
