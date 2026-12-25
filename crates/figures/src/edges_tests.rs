use super::*;
use crate::Join;
use std::f64::consts::PI;

const PLAIN: Canvas = Canvas {
    center: [0.0, 0.0],
    scale: 1.0,
};

/// Площадь со знаком: дырки вычитаются.
fn area(edges: &Edges) -> f64 {
    let twice: f64 = edges
        .0
        .iter()
        .map(|[x0, y0, x1, y1]| f64::from(*x0) * f64::from(*y1) - f64::from(*x1) * f64::from(*y0))
        .sum();
    (twice / 2.0).abs()
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= expected.abs() * 0.01 + 0.01,
        "{actual} вместо {expected}"
    );
}

fn filled(figure: Figure, size: [f64; 2]) -> f64 {
    area(&trace(&figure, size, None, PLAIN).fill)
}

fn plate(radius: f64) -> Figure {
    Figure::Rectangle {
        corners: [radius; 4],
    }
}

fn line(width: f64, side: Side) -> Line {
    Line {
        width,
        side,
        join: Join::Sharp,
        stretch: [1.0, 1.0],
    }
}

#[test]
fn every_figure_covers_what_its_numbers_say() {
    close(filled(plate(0.0), [200.0, 100.0]), 20_000.0);
    // У каждого угла пропадает квадрат без четверти круга.
    close(
        filled(plate(20.0), [200.0, 100.0]),
        20_000.0 - 400.0 * (4.0 - PI),
    );
    let ellipse = |hole, sweep_degrees| Figure::Ellipse {
        hole,
        start_degrees: 0.0,
        sweep_degrees,
    };
    close(filled(ellipse(0.0, 360.0), [200.0, 100.0]), PI * 5000.0);
    close(filled(ellipse(0.5, 360.0), [200.0, 200.0]), PI * 7500.0);
    close(filled(ellipse(0.5, 90.0), [200.0, 200.0]), PI * 1875.0);
    let hexagon = Figure::Polygon {
        sides: 6,
        rounding: 0.0,
    };
    close(
        filled(hexagon, [200.0, 200.0]),
        1.5 * 3.0_f64.sqrt() * 10_000.0,
    );
}

/// Углы, которым тесно, уменьшаются вместе и не заходят друг за друга.
#[test]
fn corners_that_do_not_fit_shrink_together() {
    let pill = trace(&plate(500.0), [300.0, 100.0], None, PLAIN);
    close(area(&pill.fill), 20_000.0 + PI * 2500.0);
    assert_eq!(pill.bounds(), Some([-150.0, -50.0, 150.0, 50.0]));
    let one_side = Figure::Rectangle {
        corners: [0.0, 30.0, 30.0, 0.0],
    };
    close(
        filled(one_side, [200.0, 100.0]),
        20_000.0 - 900.0 * (2.0 - PI / 2.0),
    );
}

#[test]
fn a_star_grows_thinner_with_its_waist_and_rounds_both_ways() {
    let star = |waist, tip_rounding, notch_rounding| Figure::Star {
        tips: 5,
        waist,
        tip_rounding,
        notch_rounding,
    };
    let size = [200.0, 200.0];
    let sharp = filled(star(0.4, 0.0, 0.0), size);
    assert!(filled(star(0.2, 0.0, 0.0), size) < sharp);
    assert!(filled(star(0.4, 10.0, 0.0), size) < sharp, "лучи стёрты");
    assert!(filled(star(0.4, 0.0, 10.0), size) > sharp, "впадины залиты");
}

#[test]
fn a_line_lies_on_the_side_it_was_asked_to() {
    let size = [200.0, 100.0];
    let ring = |side| trace(&plate(0.0), size, Some(&line(10.0, side)), PLAIN);
    let inside = ring(Side::Inside);
    close(area(&inside.line), 20_000.0 - 180.0 * 80.0);
    assert_eq!(inside.bounds(), Some([-100.0, -50.0, 100.0, 50.0]));
    let outside = ring(Side::Outside);
    // Острый угол доведён до конца, а не срезан.
    close(area(&outside.line), 220.0 * 120.0 - 20_000.0);
    assert_eq!(outside.bounds(), Some([-110.0, -60.0, 110.0, 60.0]));
    close(area(&ring(Side::Middle).line), 210.0 * 110.0 - 190.0 * 90.0);
}

/// Фигуру растянули вчетверо вширь: на экране обводка одинаковая со всех сторон.
#[test]
fn a_line_does_not_grow_with_the_figure() {
    let stretched = Line {
        stretch: [4.0, 1.0],
        ..line(8.0, Side::Outside)
    };
    let traced = trace(&plate(0.0), [100.0, 100.0], Some(&stretched), PLAIN);
    assert_eq!(traced.bounds(), Some([-52.0, -58.0, 52.0, 58.0]));
}

#[test]
fn a_callout_is_one_outline_with_its_tail() {
    let callout = |tail| Figure::Callout {
        rounding: 0.0,
        tail,
        tail_width: 40.0,
    };
    let size = [200.0, 100.0];
    let speaking = trace(
        &callout([0.0, 120.0]),
        size,
        Some(&line(4.0, Side::Inside)),
        PLAIN,
    );
    let bounds = speaking.bounds().unwrap();
    assert_eq!((bounds[1], bounds[3]), (-50.0, 120.0));
    // Поперёк хвоста обводки нет: внутри фигуры на её старом нижнем краю пусто.
    let crosses = |edges: &Edges| {
        let hits = edges.0.iter().filter(|[x0, y0, x1, y1]| {
            let is_across = (*x0 > 0.0) != (*x1 > 0.0);
            is_across && (*y0 - 50.0).abs() < 6.0 && (*y1 - 50.0).abs() < 6.0
        });
        hits.count()
    };
    assert_eq!(crosses(&speaking.line), 0);
    assert_eq!(
        filled(callout([10.0, 10.0]), size),
        20_000.0,
        "хвост внутри"
    );
}

/// Чужой проект или пружина могут дать любые числа: падать на них нельзя.
#[test]
fn odd_numbers_give_an_empty_or_a_finite_figure() {
    let odd = [0.0, -5.0, 1e-9, 1e6, f64::NAN];
    for side in odd {
        for figure in [
            plate(side),
            Figure::Star {
                tips: 0,
                waist: side,
                tip_rounding: side,
                notch_rounding: side,
            },
            Figure::Ellipse {
                hole: side,
                start_degrees: side,
                sweep_degrees: side,
            },
            Figure::Callout {
                rounding: side,
                tail: [side, side],
                tail_width: side,
            },
        ] {
            for size in [[side, 100.0], [100.0, 100.0]] {
                let line = line(side, Side::Outside);
                let traced = trace(&figure, size, Some(&line), PLAIN);
                let numbers = traced.fill.0.iter().chain(&traced.line.0).flatten();
                assert!(numbers.copied().all(f32::is_finite), "{figure:?} {size:?}");
            }
        }
    }
}
