//! Мазки правки: что они велят форме и сети края и как едут за картинкой от кадра к кадру.
//!
//! Мазок хранится линией, а не картинкой, поэтому от пересчёта он не размывается. Точки линии сдвигаются вместе с тем,
//! что под ними видно. Когда картинка под мазком потерялась, он отпускает: велеть наугад хуже, чем промолчать.
use super::{drift::Way, film::Cover};
use crate::timeline::{Does, Figure, Line, Mark, PixelSize};
use neural::matte::Order;

/// Сердцевина мазка — эта доля его полуширины: в ней слово человека окончательное, а кайму вокруг разбирает сеть.
/// Сама ширина мазка — выбор человека, а доля подобрана под то, как точно водят мышью.
const CORE: f32 = 0.5;
/// До этой доли полуширины мазок меняет и саму форму, которую поведёт трекер.
const SHAPED: f32 = 0.75;
/// Сдвигу, который туда и обратно не сошёлся на такую долю высоты кадра, верить нельзя.
const DOUBTFUL: f32 = 0.01;
/// Столько же, но накоплено за всю дорогу: мазок уже не там, где его поставили.
const LOST: f32 = 0.03;
/// Точки линии стоят не реже этой доли высоты кадра: между ними картинка может поехать по-разному.
const STEP: f32 = 0.02;
/// На стольких клетках слово человека сходит на нет, чтобы на готовой маске не было видно самих клеток.
const FALL: f32 = 1.5;
/// На столько клеток от проведённой точно линии сеть не вправе увести край.
const HELD: f32 = 12.0;

struct Carried {
    mark: Mark,
    /// Сколько ошибки накопилось, в долях высоты кадра.
    error: f32,
}

/// Мазки одной правки там, где они сейчас.
pub(super) struct Marks {
    marks: Vec<Carried>,
    /// Ширина кадра, делённая на высоту.
    aspect: f32,
}

impl Marks {
    pub(super) fn new(marks: &[Mark], size: PixelSize) -> Self {
        let aspect = size.width as f32 / size.height.max(1) as f32;
        let marks = marks.iter().map(|mark| Carried {
            mark: Mark {
                points: dense(&mark.points, mark.figure, aspect),
                ..*mark
            },
            error: 0.0,
        });
        Self {
            marks: marks.collect(),
            aspect,
        }
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// Форма после мазков.
    pub(super) fn shape(&self, shape: &Cover) -> Cover {
        let mut shape = shape.clone();
        for Carried { mark, .. } in &self.marks {
            let share = match mark.does {
                Does::Add => u8::MAX,
                Does::Remove => 0,
                Does::Look => continue,
            };
            let reach = match mark.figure {
                Figure::Stroke { reach } => reach * SHAPED,
                Figure::Area { .. } => 0.0,
            };
            self.each_cell(mark, [shape.width, shape.height], reach, |place, depth| {
                if depth >= 0.0 {
                    shape.points[place] = share;
                }
            });
        }
        shape
    }

    /// Что мазки велят сети края. `shape` — форма после [`Self::shape`], `before` — до неё.
    pub(super) fn orders(&self, before: &Cover, shape: &Cover) -> Vec<Order> {
        if self.is_empty() {
            return Vec::new();
        }
        let grid = [shape.width, shape.height];
        let cell = 1.0 / shape.height as f32;
        let mut orders = vec![Order::None; shape.points.len()];
        for Carried { mark, .. } in &self.marks {
            let sure = match mark.does {
                Does::Add => Order::Object,
                Does::Remove => Order::Ground,
                Does::Look => Order::Look,
            };
            // Там, где трекер и так согласен, разбирать нечего: внутри предмета сеть могла бы найти дырку.
            let is_agreed = |place: usize| match mark.does {
                Does::Add => before.points[place] >= 128,
                Does::Remove => before.points[place] < 128,
                Does::Look => false,
            };
            let (reach, rim, held) = match mark.figure {
                Figure::Stroke { reach } => {
                    // Тоньше сетки мазок не бывает: иначе он мог бы пройти мимо всех клеток.
                    let reach = reach.max(1.5 * cell);
                    (reach, reach * (1.0 - CORE), None)
                }
                Figure::Area { line } => match line {
                    Line::Snaps { reach } => (0.0, reach.max(cell), None),
                    Line::Exact => (0.0, cell, Some(HELD * cell)),
                },
            };
            let spare = reach + held.unwrap_or(0.0);
            self.each_cell(mark, grid, spare, |place, depth| {
                // Глубина внутри самого мазка: `each_cell` считает её вместе с запасом.
                let depth = depth - held.unwrap_or(0.0);
                if depth >= rim {
                    orders[place] = sure;
                } else if depth >= 0.0 {
                    if !is_agreed(place) {
                        orders[place] = Order::Look;
                    }
                } else if held.is_some_and(|held| depth >= -held) && depth < -cell {
                    orders[place] = match shape.points[place] >= 128 {
                        true => Order::Object,
                        false => Order::Ground,
                    };
                }
            });
        }
        orders
    }

    /// Сглаживает границу, по которой мазок разрезал сплошное место: сеть отвечает клетками, и без этого там
    /// осталась бы лесенка. `cells` — клеток приказа по высоте кадра.
    pub(super) fn soften(&self, matte: &mut Cover, cells: u32) {
        let cell = 1.0 / cells as f32;
        let grid = [matte.width, matte.height];
        for Carried { mark, .. } in &self.marks {
            let is_added = match mark.does {
                Does::Add => true,
                Does::Remove => false,
                Does::Look => continue,
            };
            // На какой глубине слово человека окончательное и на сколько оно сходит на нет.
            let (reach, sure) = match mark.figure {
                Figure::Stroke { reach } => {
                    let reach = reach.max(1.5 * cell);
                    (reach, reach * (1.0 - CORE) - cell)
                }
                Figure::Area { line } => match line {
                    Line::Snaps { reach } => (0.0, reach.max(cell) - cell),
                    Line::Exact => (cell, 1.5 * cell),
                },
            };
            let fall = FALL * cell;
            self.each_cell(mark, grid, reach, |place, depth| {
                let share = ((depth - sure + fall) / fall).clamp(0.0, 1.0);
                let point = &mut matte.points[place];
                let wanted = (share * 255.0) as u8;
                *point = match is_added {
                    true => (*point).max(wanted),
                    false => (*point).min(255 - wanted),
                };
            });
        }
    }

    /// Обходит клетки рядом с мазком. Глубина — в долях высоты кадра: ноль на краю мазка вместе с запасом `reach`,
    /// внутри больше нуля.
    fn each_cell(
        &self,
        mark: &Mark,
        [columns, rows]: [u32; 2],
        reach: f32,
        mut visit: impl FnMut(usize, f32),
    ) {
        let points: Vec<[f32; 2]> = mark.points.iter().map(|at| self.even(*at)).collect();
        let is_area = matches!(mark.figure, Figure::Area { .. });
        let Some(first) = points.first() else {
            return;
        };
        let (low, high) = points.iter().fold((*first, *first), |(low, high), at| {
            (
                [0, 1].map(|axis| low[axis].min(at[axis])),
                [0, 1].map(|axis| high[axis].max(at[axis])),
            )
        });
        let scale = [columns as f32 / self.aspect, rows as f32];
        let sides = [columns, rows];
        let start = [0, 1].map(|axis| ((low[axis] - reach) * scale[axis]).floor().max(0.0) as u32);
        let end = [0, 1].map(|axis| {
            let end = ((high[axis] + reach) * scale[axis]).ceil().max(0.0) as u32;
            (end + 1).min(sides[axis])
        });
        for row in start[1]..end[1] {
            for column in start[0]..end[0] {
                let at = [
                    (column as f32 + 0.5) / scale[0],
                    (row as f32 + 0.5) / scale[1],
                ];
                let far = distance(&points, at, is_area);
                let depth = if is_area && is_inside(&points, at) {
                    far + reach
                } else {
                    reach - far
                };
                visit((row * columns + column) as usize, depth);
            }
        }
    }

    /// Место в долях высоты кадра по обеим осям: так расстояния во все стороны одинаковы.
    fn even(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [x * self.aspect, y]
    }

    /// Сдвигает мазки на следующий кадр. Потерянные исчезают.
    pub(super) fn follow(&mut self, way: &Way) {
        let height = way.size.height as f32;
        let size = [way.size.width as f32, height];
        for carried in &mut self.marks {
            let points = carried.mark.points.iter();
            let steps: Vec<([f32; 2], f32)> = points
                .map(|at| way.step([0, 1].map(|axis| at[axis] * size[axis])))
                .map(|(shift, error)| (shift, error / height))
                .collect();
            let sure = || steps.iter().filter(|(_, error)| *error < DOUBTFUL);
            let count = sure().count();
            if count == 0 {
                carried.error = f32::INFINITY;
                continue;
            }
            let mean = |axis: usize| sure().map(|(shift, _)| shift[axis]).sum::<f32>();
            let mean = [mean(0) / count as f32, mean(1) / count as f32];
            carried.error += sure().map(|(_, error)| error).sum::<f32>() / count as f32;
            // Половина точек без опоры — это уже не мелкая помеха.
            if count * 2 < steps.len() {
                carried.error += DOUBTFUL;
            }
            for (at, (shift, error)) in carried.mark.points.iter_mut().zip(&steps) {
                let shift = if *error < DOUBTFUL { *shift } else { mean };
                *at = [0, 1].map(|axis| at[axis] + shift[axis] / size[axis]);
            }
        }
        self.marks.retain(|carried| carried.error < LOST);
    }
}

/// Та же линия, но с точками почаще.
fn dense(points: &[[f32; 2]], figure: Figure, aspect: f32) -> Vec<[f32; 2]> {
    let is_ring = matches!(figure, Figure::Area { .. });
    let mut result = Vec::with_capacity(points.len());
    for (number, from) in points.iter().enumerate() {
        result.push(*from);
        let next = match points.get(number + 1) {
            Some(next) => next,
            None if is_ring => &points[0],
            None => break,
        };
        let away = [0, 1].map(|axis| next[axis] - from[axis]);
        let parts = ((away[0] * aspect).hypot(away[1]) / STEP).ceil().max(1.0);
        for part in 1..parts as u32 {
            let share = part as f32 / parts;
            result.push([0, 1].map(|axis| from[axis] + away[axis] * share));
        }
    }
    result
}

/// Расстояние до линии. Кольцо замкнуто.
fn distance(points: &[[f32; 2]], at: [f32; 2], is_ring: bool) -> f32 {
    let closing = [points[points.len() - 1], points[0]];
    let sides = points.windows(2).map(|side| [side[0], side[1]]);
    let sides = sides.chain((is_ring || points.len() == 1).then_some(closing));
    sides
        .map(|[from, to]| {
            let along = [0, 1].map(|axis| to[axis] - from[axis]);
            let away = [0, 1].map(|axis| at[axis] - from[axis]);
            let length = along[0] * along[0] + along[1] * along[1];
            let share = if length > 0.0 {
                ((away[0] * along[0] + away[1] * along[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (away[0] - along[0] * share).hypot(away[1] - along[1] * share)
        })
        .fold(f32::INFINITY, f32::min)
}

/// Внутри ли кольца точка: луч вправо пересекает его нечётное число раз.
fn is_inside(ring: &[[f32; 2]], [x, y]: [f32; 2]) -> bool {
    let mut is_inside = false;
    let mut last = ring[ring.len() - 1];
    for point in ring {
        if (point[1] > y) != (last[1] > y) {
            let share = (y - point[1]) / (last[1] - point[1]);
            if x < point[0] + share * (last[0] - point[0]) {
                is_inside = !is_inside;
            }
        }
        last = *point;
    }
    is_inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpu::Size;

    const SIZE: PixelSize = PixelSize {
        width: 640,
        height: 360,
    };
    const SIDE: u32 = 64;

    /// Левая половина — предмет.
    fn half() -> Cover {
        let cells = 0..SIDE * SIDE;
        Cover {
            width: SIDE,
            height: SIDE,
            points: cells
                .map(|cell| if cell % SIDE < 32 { 255 } else { 0 })
                .collect(),
        }
    }

    fn mark(does: Does, figure: Figure, points: &[[f32; 2]]) -> Mark {
        Mark {
            does,
            figure,
            points: points.to_vec(),
        }
    }

    fn at(x: f32, y: f32) -> usize {
        ((y * SIDE as f32) as u32 * SIDE + (x * SIDE as f32) as u32) as usize
    }

    fn told(marks: &[Mark]) -> (Cover, Vec<Order>) {
        let marks = Marks::new(marks, SIZE);
        let shape = marks.shape(&half());
        let orders = marks.orders(&half(), &shape);
        (shape, orders)
    }

    #[test]
    fn a_stroke_is_sure_in_the_middle_and_asks_the_network_about_its_rim() {
        let stroke = Figure::Stroke { reach: 0.1 };
        let line = [[0.4, 0.5], [0.8, 0.5]];
        let (shape, orders) = told(&[mark(Does::Add, stroke, &line)]);
        assert_eq!(shape.points[at(0.7, 0.5)], 255);
        assert_eq!(shape.points[at(0.7, 0.7)], 0);
        assert_eq!(orders[at(0.7, 0.51)], Order::Object);
        assert_eq!(orders[at(0.7, 0.58)], Order::Look);
        assert_eq!(orders[at(0.42, 0.58)], Order::None, "там и так предмет");
        assert_eq!(orders[at(0.7, 0.7)], Order::None);

        let (shape, orders) = told(&[mark(Does::Remove, stroke, &line)]);
        assert_eq!(shape.points[at(0.45, 0.5)], 0);
        assert_eq!(orders[at(0.45, 0.51)], Order::Ground);
        assert_eq!(orders[at(0.45, 0.58)], Order::Look);

        // «Посмотри внимательно» форму не меняет.
        let (shape, orders) = told(&[mark(Does::Look, stroke, &line)]);
        assert_eq!(shape, half());
        assert_eq!(orders[at(0.7, 0.51)], Order::Look);
    }

    #[test]
    fn a_later_stroke_wins_and_a_tap_is_a_stroke_too() {
        let stroke = Figure::Stroke { reach: 0.1 };
        let tap = [[0.7, 0.5]];
        let marks = [
            mark(Does::Add, stroke, &tap),
            mark(Does::Remove, stroke, &tap),
        ];
        let (shape, orders) = told(&marks);
        assert_eq!(shape.points[at(0.7, 0.5)], 0);
        assert_eq!(orders[at(0.7, 0.5)], Order::Ground);
    }

    #[test]
    fn an_exact_line_holds_the_edge_and_a_snapping_one_lets_the_network_choose() {
        let ring = [[0.4, 0.3], [0.7, 0.3], [0.7, 0.7], [0.4, 0.7]];
        let figure = |line| Figure::Area { line };
        let exact = mark(Does::Add, figure(Line::Exact), &ring);
        let (shape, orders) = told(&[exact]);
        assert_eq!(shape.points[at(0.65, 0.5)], 255);
        assert_eq!(orders[at(0.6, 0.5)], Order::Object);
        assert_eq!(
            orders[at(0.75, 0.5)],
            Order::Ground,
            "за линию край не уйдёт"
        );
        assert_eq!(orders[at(0.35, 0.5)], Order::Object, "прежний предмет цел");
        let snapping = mark(Does::Add, figure(Line::Snaps { reach: 0.1 }), &ring);
        let (_, orders) = told(&[snapping]);
        assert_eq!(orders[at(0.68, 0.5)], Order::Look);
        assert_eq!(orders[at(0.6, 0.5)], Order::Object);
        assert_eq!(orders[at(0.75, 0.5)], Order::None);
    }

    #[test]
    fn the_cut_through_a_solid_place_has_no_steps() {
        let line = [[0.2, 0.2], [0.3, 0.8]];
        let marks = Marks::new(
            &[mark(Does::Remove, Figure::Stroke { reach: 0.1 }, &line)],
            SIZE,
        );
        let (width, height) = (SIZE.width, SIZE.height);
        // Сеть ответила клетками: внутри сердцевины — ноль, рядом — единица.
        let core = |x: u32, y: u32| {
            let at = [x, y].map(|side| (side / 8 * 8 + 4) as f32 / height as f32);
            let line = line.map(|at| [at[0] * 16.0 / 9.0, at[1]]);
            distance(&line, at, false) <= 0.05
        };
        let points = (0..width * height).map(|place| {
            if core(place % width, place / width) {
                0
            } else {
                255
            }
        });
        let mut matte = Cover {
            width,
            height,
            points: points.collect(),
        };
        let steepest = |matte: &Cover| {
            let rows = matte.points.chunks(width as usize);
            let steps = rows.flat_map(|row| row.windows(2).map(|pair| pair[0].abs_diff(pair[1])));
            steps.max().unwrap()
        };
        assert_eq!(steepest(&matte), 255);
        marks.soften(&mut matte, 45);
        assert!(steepest(&matte) < 60, "{}", steepest(&matte));
        assert_eq!(matte.points[(height / 2 * width + width / 4) as usize], 0);
        assert_eq!(matte.points[(height / 2 * width + width / 2) as usize], 255);
    }

    /// Весь кадр едет на `shift` точек; обратно сдвиг сходится с ошибкой `error`.
    fn way(shift: [f32; 2], error: f32) -> Way {
        let nodes = Size::new(80, 45);
        Way {
            size: Size::new(640, 360),
            nodes,
            there: vec![shift; 80 * 45],
            back: vec![[error - shift[0], -shift[1]]; 80 * 45],
        }
    }

    #[test]
    fn strokes_ride_with_the_picture_and_let_go_when_it_is_lost() {
        let stroke = mark(
            Does::Add,
            Figure::Stroke { reach: 0.05 },
            &[[0.2, 0.5], [0.4, 0.5]],
        );
        let mut marks = Marks::new(&[stroke], SIZE);
        for _ in 0..10 {
            marks.follow(&way([6.4, -3.6], 0.0));
        }
        let last = *marks.marks[0].mark.points.last().unwrap();
        assert!(
            (last[0] - 0.5).abs() < 1e-3 && (last[1] - 0.4).abs() < 1e-3,
            "{last:?}"
        );
        // Мелкая ошибка копится, и мазок в конце концов отпускает.
        for _ in 0..3 {
            marks.follow(&way([0.0; 2], 1.0));
        }
        assert!(!marks.is_empty());
        for _ in 0..10 {
            marks.follow(&way([0.0; 2], 1.0));
        }
        assert!(marks.is_empty());
        // Картинка сменилась: опереться не на что ни одной точке.
        let mut marks = Marks::new(
            &[mark(
                Does::Look,
                Figure::Stroke { reach: 0.05 },
                &[[0.5; 2]],
            )],
            SIZE,
        );
        marks.follow(&way([0.0; 2], 40.0));
        assert!(marks.is_empty());
    }
}
