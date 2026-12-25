//! Какая точка одного контура становится какой точкой другого.
//!
//! Сначала выбирают начало и направление, при которых контурам идти друг до друга ближе всего. Потом
//! соседние углы притягиваются: угол квадрата становится лучом звезды, а не вырастает рядом с ним.
use crate::run::Run;
use kurbo::{Point, Vec2};
use std::f64::consts::PI;

/// Во скольких местах сверяют контуры, выбирая начало.
const SAMPLES: usize = 96;
/// Сколько раз уточняют начало между двумя местами: каждый раз вдвое.
const HALVINGS: usize = 12;
/// Насколько одно начало должно быть лучше другого, чтобы его предпочли.
const BETTER: f64 = 1e-9;
/// Углы, разошедшиеся дальше этой доли пути, парой не считаются.
const NEAR: f64 = 0.1;
/// Поворот круче этого — угол. У плавной кривой шаги много мельче.
const SHARP: f64 = PI / 6.0;
/// Во сколько раз быстрее соседнего может идти кусок между двумя парами углов.
const UNEVEN: f64 = 4.0;

/// Начало и направление обхода второй ломаной.
#[derive(Clone, Copy)]
struct Turn {
    start: f64,
    is_closed: bool,
    is_backward: bool,
}

impl Turn {
    /// Доля пути первой ломаной, если обе идут в одну сторону. Сама себе обратная.
    fn along(self, mark: f64) -> f64 {
        if self.is_backward { 1.0 - mark } else { mark }
    }

    fn shifted(self, mark: f64, start: f64) -> f64 {
        if self.is_closed {
            (mark + start).rem_euclid(1.0)
        } else {
            mark
        }
    }

    fn best(from: &Run, to: &Run) -> Self {
        // У тел направление обхода одно. А линию могли провести с любого конца.
        let ways: &[bool] = if from.is_closed {
            &[false]
        } else {
            &[false, true]
        };
        let starts = if to.is_closed { SAMPLES } else { 1 };
        let own = sampled(from);
        let (middle, size) = (middle_of(to), to.length().max(f64::MIN_POSITIVE));
        let cost = |turn: Self| {
            let places = own.iter().enumerate().map(|(index, own)| {
                let mark = turn.along(place_of(index, from.is_closed));
                let mark = turn.shifted(mark, turn.start);
                ((to.at(mark * to.length()) - middle) / size - *own).hypot2()
            });
            places.sum::<f64>()
        };
        let mut best = Self {
            start: 0.0,
            is_closed: to.is_closed,
            is_backward: false,
        };
        let mut least = f64::INFINITY;
        let mut consider = |turn: Self, best: &mut Self| {
            let cost = cost(turn);
            // Почти равные начала бывают у симметричных фигур: берётся первое, а не случайное.
            if cost < least - BETTER {
                (*best, least) = (turn, cost);
            }
        };
        for is_backward in ways {
            for start in 0..starts {
                let turn = Self {
                    start: start as f64 / SAMPLES as f64,
                    is_backward: *is_backward,
                    ..best
                };
                consider(turn, &mut best);
            }
        }
        if to.is_closed {
            let mut step = 0.5 / SAMPLES as f64;
            for _ in 0..HALVINGS {
                let start = best.start;
                for shift in [-step, step] {
                    let turn = Self {
                        start: start + shift,
                        ..best
                    };
                    consider(turn, &mut best);
                }
                step /= 2.0;
            }
        }
        best
    }
}

pub(crate) struct Fit {
    turn: Turn,
    /// Пары мест: доли пути первой ломаной и второй от её начала. Обе возрастают, между парами точки
    /// идут ровно.
    pairs: Vec<(f64, f64)>,
}

impl Fit {
    pub(crate) fn best(from: &Run, to: &Run) -> Self {
        let turn = Turn::best(from, to);
        let mut pairs = corner_pairs(from, to, turn);
        if turn.is_closed {
            // Замкнутый путь продолжается за своими краями тем же самым.
            let around = |shift: f64| {
                let pairs = pairs.iter();
                pairs.map(move |(own, other)| (own + shift, other + shift))
            };
            pairs = around(-1.0).chain(around(0.0)).chain(around(1.0)).collect();
        } else {
            pairs.insert(0, (0.0, 0.0));
            pairs.push((1.0, 1.0));
        }
        Self { turn, pairs }
    }

    /// Доля пути второй ломаной для доли первой.
    pub(crate) fn ahead(&self, mark: f64) -> f64 {
        let place = self.moved(self.turn.along(mark), |pair| pair);
        self.turn.shifted(place, self.turn.start)
    }

    /// Обратно: где на первой ломаной стоит место второй.
    pub(crate) fn back(&self, mark: f64) -> f64 {
        let mark = self.turn.shifted(mark, -self.turn.start);
        let place = self.moved(mark, |(own, other)| (other, own));
        self.turn.along(self.turn.shifted(place, 0.0))
    }

    fn moved(&self, mark: f64, sides: impl Fn((f64, f64)) -> (f64, f64)) -> f64 {
        let next = self.pairs.partition_point(|pair| sides(*pair).0 <= mark);
        let neighbours = next.checked_sub(1).zip(self.pairs.get(next));
        let Some((before, after)) = neighbours else {
            // Одинокая пара или ни одной: весь путь сдвинут одинаково.
            let shift = self.pairs.first().map(|pair| sides(*pair));
            return mark + shift.map_or(0.0, |(own, other)| other - own);
        };
        let ((from, to), (own_end, other_end)) = (sides(self.pairs[before]), sides(*after));
        to + (mark - from) / (own_end - from) * (other_end - to)
    }
}

/// Угол контура: доля пути и поворот, с его стороной.
type Corner = (f64, f64);

/// Углы, которые станут друг другом: поворачивают в одну сторону и стоят рядом. Порядок сохраняется.
fn corner_pairs(from: &Run, to: &Run, turn: Turn) -> Vec<(f64, f64)> {
    let side = if turn.is_backward { -1.0 } else { 1.0 };
    let own = corners(from);
    let own: Vec<Corner> = own
        .into_iter()
        .map(|(mark, angle)| (turn.along(mark), angle * side))
        .collect();
    let other = corners(to).into_iter();
    let other: Vec<Corner> = other
        .map(|(mark, angle)| (turn.shifted(mark, -turn.start), angle))
        .collect();
    let mut near = Vec::new();
    for (mark, angle) in &own {
        for (place, other) in &other {
            // Через начало замкнутого пути до соседа бывает ближе.
            let apart = place - mark;
            let apart = if turn.is_closed {
                apart - apart.round()
            } else {
                apart
            };
            if apart.abs() <= NEAR && angle * other > 0.0 {
                near.push((*mark, mark + apart));
            }
        }
    }
    near.sort_by(|one, two| (one.1 - one.0).abs().total_cmp(&(two.1 - two.0).abs()));
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for pair in near {
        let shifts: &[f64] = if turn.is_closed {
            &[-1.0, 0.0, 1.0]
        } else {
            &[0.0]
        };
        let agrees = kept.iter().all(|known| {
            shifts.iter().all(|shift| {
                let own = pair.0 - known.0 - shift;
                let other = pair.1 - known.1 - shift;
                let pace = other / own;
                // Угол занят, порядок сломан или кусок пришлось бы сжать в точку.
                pace.is_finite() && (1.0 / UNEVEN..=UNEVEN).contains(&pace)
            })
        });
        if agrees {
            kept.push(pair);
        }
    }
    kept.sort_by(|one, two| one.0.total_cmp(&two.0));
    kept
}

fn corners(run: &Run) -> Vec<Corner> {
    let whole = run.length().max(f64::MIN_POSITIVE);
    let marked: Vec<(Point, f64)> = run.marked().collect();
    let last = marked.len().saturating_sub(1);
    // У незамкнутой линии на концах углов нет, а у замкнутой первая точка повторена последней.
    let range = if run.is_closed { 0..last } else { 1..last };
    let found = range.filter_map(|index| {
        let before = if index == 0 { last - 1 } else { index - 1 };
        let one = marked[index].0 - marked[before].0;
        let other = marked[index + 1].0 - marked[index].0;
        let angle = one.cross(other).atan2(one.dot(other));
        (angle.abs() > SHARP).then_some((marked[index].1 / whole, angle))
    });
    found.collect()
}

const fn place_of(index: usize, is_closed: bool) -> f64 {
    let last = if is_closed { SAMPLES } else { SAMPLES - 1 };
    index as f64 / last as f64
}

/// Места ломаной от её середины, в долях её длины: размер и место при сверке не важны.
fn sampled(run: &Run) -> Vec<Vec2> {
    let (middle, size) = (middle_of(run), run.length().max(f64::MIN_POSITIVE));
    let marks = (0..SAMPLES).map(|index| place_of(index, run.is_closed));
    marks
        .map(|mark| (run.at(mark * run.length()) - middle) / size)
        .collect()
}

/// Середина по длине: густота точек на неё не влияет.
pub(crate) fn middle_of(run: &Run) -> Point {
    let points = run.points();
    let mut sum = Vec2::ZERO;
    let mut length = 0.0;
    for pair in points.windows(2) {
        let own = pair[0].distance(pair[1]);
        sum += pair[0].midpoint(pair[1]).to_vec2() * own;
        length += own;
    }
    if length > 0.0 {
        (sum / length).to_point()
    } else {
        points.first().copied().unwrap_or_default()
    }
}
