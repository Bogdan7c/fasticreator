use super::*;
use crate::{Canvas, Traced, outlines::Outlines, trace};
use std::f64::consts::PI;

const SIZE: [f64; 2] = [200.0, 200.0];

fn circle(hole: f64) -> Figure {
    Figure::Ellipse {
        hole,
        start_degrees: 0.0,
        sweep_degrees: 360.0,
    }
}

const fn star() -> Figure {
    Figure::Star {
        tips: 5,
        waist: 0.5,
        tip_rounding: 0.0,
        notch_rounding: 0.0,
    }
}

const fn square() -> Figure {
    Figure::Rectangle { corners: [0.0; 4] }
}

fn between(from: &Figure, to: &Figure, share: f64) -> Figure {
    Figure::Between(Box::new(Between::new(from.clone(), to.clone(), share)))
}

fn traced(figure: &Figure) -> Traced {
    let canvas = Canvas {
        center: [0.0; 2],
        scale: 1.0,
    };
    trace(figure, SIZE, None, canvas)
}

/// Площадь по краям: дырки вычитаются сами, потому что обходят их в обратную сторону.
fn area(figure: &Figure) -> f64 {
    let doubled = traced(figure).fill.0.into_iter();
    let doubled = doubled.map(|[x0, y0, x1, y1]| f64::from(x0 * y1 - x1 * y0));
    (doubled.sum::<f64>() / 2.0).abs()
}

/// Круг становится звездой прямо: площадь всё время между двумя, а звезда остаётся прямой, без поворота.
#[test]
fn a_circle_becomes_a_star_without_turning_inside_out() {
    let (from, to) = (area(&circle(0.0)), area(&star()));
    assert!((from - PI * 1e4).abs() < 50.0);
    let mut last = from;
    for step in 1..10 {
        let middle = between(&circle(0.0), &star(), f64::from(step) / 10.0);
        let now = area(&middle);
        assert!(now < last && now > to, "{step}: {last} -> {now} -> {to}");
        last = now;
        let [left, top, right, bottom] = traced(&middle).bounds().unwrap();
        assert!(
            (left + right).abs() < 0.5,
            "{step}: перекосило {left} {right}"
        );
        assert!(
            (top + 100.0).abs() < 0.5 && bottom < 100.5,
            "{step}: {top} {bottom}"
        );
    }
}

/// Где бы ни начинался контур, путь самый короткий: квадрат в такой же квадрат, начатый с другого угла,
/// стоит на месте.
#[test]
fn the_start_of_the_outline_does_not_matter() {
    let knots = [
        [-100.0, -100.0],
        [100.0, -100.0],
        [100.0, 100.0],
        [-100.0, 100.0],
    ];
    let turned = |first: usize, is_backward: bool| {
        let mut points: Vec<_> = (0..4).map(|index| knots[(index + first) % 4]).collect();
        if is_backward {
            points.reverse();
        }
        let track = Track {
            knots: points
                .iter()
                .map(|at| Knot {
                    at: *at,
                    ..Knot::default()
                })
                .collect(),
            is_closed: true,
        };
        let piece = crate::Piece {
            tracks: vec![track],
            rule: crate::Rule::Winding,
        };
        Figure::Outlines(Outlines::centered(vec![piece]).unwrap().0)
    };
    for first in 0..4 {
        for is_backward in [false, true] {
            let middle = between(&square(), &turned(first, is_backward), 0.5);
            assert!(
                (area(&middle) - 4e4).abs() < 1.0,
                "{first} {is_backward}: {}",
                area(&middle)
            );
        }
    }
}

/// Дырка зарастает из краёв к середине, а не пропадает рывком и не вылезает наружу пятном.
#[test]
fn a_hole_closes_gradually() {
    let areas =
        [0.0, 0.25, 0.5, 0.75, 1.0].map(|share| area(&between(&circle(0.6), &circle(0.0), share)));
    assert!(areas.windows(2).all(|pair| pair[0] < pair[1]), "{areas:?}");
    let half = PI * 1e4 * (1.0 - 0.3_f64.powi(2));
    assert!((areas[2] - half).abs() < 30.0, "{} и {half}", areas[2]);
    for share in [0.2, 0.5, 0.8] {
        let bounds = traced(&between(&circle(0.9), &star(), share))
            .bounds()
            .unwrap();
        assert!(bounds.iter().all(|side| side.abs() < 100.5), "{bounds:?}");
    }
}

/// Один путь в двух положениях идёт точка в точку, а линию с другим числом точек ведёт ближайшим краем.
#[test]
fn a_pen_path_moves_point_by_point() {
    let line = |points: &[[f64; 2]]| {
        let knots = points.iter().map(|at| Knot {
            at: *at,
            ..Knot::default()
        });
        Figure::Track(Track {
            knots: knots.collect(),
            is_closed: false,
        })
    };
    let ends = |figure: &Figure| {
        let runs = runs(&figure.path(SIZE), CLOSE);
        let points = runs[0].points();
        (points[0], points[points.len() - 1])
    };
    let moved = between(
        &line(&[[0.0, 0.0], [10.0, 0.0]]),
        &line(&[[0.0, 20.0], [30.0, 0.0]]),
        0.5,
    );
    assert_eq!(ends(&moved), (Point::new(0.0, 10.0), Point::new(20.0, 0.0)));
    // Второй путь проведён справа налево: концы всё равно остаются на своих сторонах.
    let backward = line(&[[100.0, 50.0], [40.0, 0.0], [0.0, 50.0]]);
    let (left, right) = ends(&between(&line(&[[0.0, 0.0], [100.0, 0.0]]), &backward, 0.5));
    assert_eq!(
        (left, right),
        (Point::new(0.0, 25.0), Point::new(100.0, 25.0))
    );
    assert!(traced(&moved).fill.0.is_empty(), "у линии нет внутренности");
}

/// Пружина уводит долю за края: фигура проскакивает дальше, но не ломается.
#[test]
fn overshooting_is_drawn() {
    for share in [-0.2, 1.3] {
        let past = area(&between(&circle(0.0), &star(), share));
        assert!(past > 1000.0 && past.is_finite(), "{share}: {past}");
    }
    assert!(area(&between(&circle(0.0), &star(), 1.2)) < area(&star()));
}

/// Угол становится углом: на полпути от звезды к квадрату острых мест не больше, чем у звезды.
#[test]
fn corners_become_corners() {
    let edges = traced(&between(&star(), &square(), 0.5)).fill.0;
    let ways = edges.iter().map(|[x0, y0, x1, y1]| (x1 - x0, y1 - y0));
    let ways: Vec<_> = ways.collect();
    let turns = (0..ways.len()).filter(|index| {
        let (one, other) = (ways[*index], ways[(index + 1) % ways.len()]);
        let cross = one.0 * other.1 - one.1 * other.0;
        let dot = one.0 * other.0 + one.1 * other.1;
        cross.atan2(dot).abs() > 0.05
    });
    assert_eq!(turns.count(), 10);
}
