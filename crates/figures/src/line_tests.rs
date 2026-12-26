use crate::*;

const PLAIN: Canvas = Canvas {
    center: [0.0, 0.0],
    scale: 1.0,
};

fn area(edges: &Edges) -> f64 {
    let cross = |[x0, y0, x1, y1]: &Segment| {
        f64::from(*x0) * f64::from(*y1) - f64::from(*x1) * f64::from(*y0)
    };
    (edges.0.iter().map(cross).sum::<f64>() / 2.0).abs()
}

/// Прямая длиной 200 слева направо.
fn straight() -> Figure {
    Figure::Track(Track::arc([-100.0, 0.0], [100.0, 0.0], [0.0, 0.0]))
}

fn drawn(figure: &Figure, line: Line) -> Traced {
    trace(figure, [0.0; 2], Some(&line), PLAIN)
}

fn close(actual: f64, expected: f64) {
    let error = (actual - expected).abs();
    assert!(
        error <= expected.abs() * 0.01 + 0.05,
        "{actual} вместо {expected}"
    );
}

fn thick() -> Line {
    Line {
        width: 10.0,
        ..Line::default()
    }
}

#[test]
fn a_straight_line_is_as_long_and_thick_as_asked() {
    let line = drawn(&straight(), thick());
    close(area(&line.line), 2000.0);
    assert_eq!(line.fill, Edges::default(), "внутри линии пусто");
    let square = Line {
        cap: Cap::Square,
        ..thick()
    };
    close(area(&drawn(&straight(), square).line), 2100.0);
}

/// Дуга проходит через точку, куда дотянули её середину.
#[test]
fn an_arc_passes_where_its_middle_was_pulled() {
    let track = Track::arc([-100.0, 0.0], [100.0, 0.0], [0.0, -60.0]);
    let [[_, top], [_, bottom]] = Figure::Track(track.clone()).bounds([0.0; 2]).unwrap();
    close(top, -60.0);
    close(bottom, 0.0);
}

/// На нуле пусто, без точки, а половина — это половина. Пунктир при этом не ползёт.
#[test]
fn a_line_draws_itself_from_nothing() {
    let part = |to: f64| Line {
        drawn: [0.0, to],
        ..thick()
    };
    assert_eq!(drawn(&straight(), part(0.0)).bounds(), None);
    close(area(&drawn(&straight(), part(0.5)).line), 1000.0);
    let dashed = |to: f64| Line {
        dashes: Some(Dashes {
            dash: 30.0,
            gap: 10.0,
            shift: 0.0,
        }),
        ..part(to)
    };
    close(area(&drawn(&straight(), dashed(1.0)).line), 1500.0);
    let half = drawn(&straight(), dashed(0.5));
    close(area(&half.line), 800.0);
    assert_eq!(half.bounds().unwrap()[0], -100.0);
}

/// Кончик стрелки стоит ровно в конце линии, а сама она из-под него не торчит.
#[test]
fn an_arrow_ends_where_the_line_ends() {
    for tip in [Tip::Arrow, Tip::Triangle, Tip::Dot, Tip::Bar] {
        let line = Line {
            tips: [Tip::None, tip],
            ..thick()
        };
        let traced = drawn(&straight(), line);
        let [left, top, right, bottom] = traced.bounds().unwrap();
        close(f64::from(right), 100.0);
        assert_eq!(left, -100.0);
        close(f64::from(top + bottom), 0.0);
        let half = f64::from(bottom);
        assert!(half > 12.0 && half <= reach(&line), "{tip:?}: {half}");
    }
    // Почти не начатая стрелка мала целиком, а не торчит одним наконечником.
    let started = Line {
        tips: [Tip::None, Tip::Triangle],
        drawn: [0.0, 0.05],
        ..thick()
    };
    let [left, .., bottom] = drawn(&straight(), started).bounds().unwrap();
    assert!(left >= -100.5 && bottom < 6.0, "{left} {bottom}");
}

#[test]
fn a_tapered_line_narrows_to_a_point() {
    let taper = |taper| Line { taper, ..thick() };
    close(area(&drawn(&straight(), taper([0.5, 0.5])).line), 1000.0);
    close(area(&drawn(&straight(), taper([0.2, 0.0])).line), 1800.0);
    // Лента вдоль дуги не рвётся и не вычитается сама из себя.
    let arc = Figure::Track(Track::arc([-100.0, 0.0], [100.0, 0.0], [0.0, -80.0]));
    let whole = area(&drawn(&arc, thick()).line);
    let narrow = area(&drawn(&arc, taper([0.01, 0.01])).line);
    assert!((narrow / whole - 0.99).abs() < 0.01, "{narrow} из {whole}");
}

/// Обводка замкнутой фигуры тоже рисуется по частям, а целая остаётся кольцом без шва.
#[test]
fn an_outline_draws_itself_too() {
    let plate = Figure::Rectangle { corners: [0.0; 4] };
    let ring = |drawn, side| Line {
        drawn,
        side,
        ..thick()
    };
    let size = [200.0, 100.0];
    let traced = |line| area(&trace(&plate, size, Some(&line), PLAIN).line);
    close(traced(ring([0.0, 1.0], Side::Middle)), 6000.0);
    close(traced(ring([0.0, 0.5], Side::Middle)), 3025.0);
    close(traced(ring([0.0, 0.0], Side::Inside)), 0.0);
}

/// Цвет вдоль линии: куски идут подряд и покрывают всю её длину.
#[test]
fn steps_cover_the_whole_line_in_order() {
    let track = Figure::Track(Track::arc([-100.0, 0.0], [100.0, 0.0], [0.0, -40.0]));
    let steps = steps(&track, [0.0; 2], &thick(), PLAIN);
    assert!(steps.len() > 4);
    assert_eq!(steps[0].shares[0], 0.0);
    close(steps.last().unwrap().shares[1], 1.0);
    assert!(
        steps
            .windows(2)
            .all(|pair| pair[0].shares[1] == pair[1].shares[0])
    );
}

#[test]
fn silly_numbers_draw_nothing() {
    let broken = [
        Line {
            width: f64::NAN,
            ..thick()
        },
        Line {
            taper: [f64::INFINITY, 0.0],
            ..thick()
        },
        Line {
            drawn: [0.8, 0.2],
            ..thick()
        },
    ];
    for line in broken {
        assert_eq!(drawn(&straight(), line).bounds(), None, "{line:?}");
    }
    let nowhere = Figure::Track(Track {
        knots: [Knot::default()].into(),
        is_closed: true,
    });
    assert_eq!(drawn(&nowhere, thick()).bounds(), None);
}

/// Порванная верёвка: перо подняли, и между кусками ничего нет.
#[test]
fn a_lifted_pen_leaves_a_gap() {
    let knot = |x: f64, lifts: bool| Knot {
        at: [x, 0.0],
        lifts,
        ..Knot::default()
    };
    let knots = [
        knot(-100.0, false),
        knot(-50.0, false),
        knot(50.0, true),
        knot(100.0, false),
    ];
    let broken = Figure::Track(Track {
        knots: knots.into(),
        is_closed: false,
    });
    close(area(&drawn(&broken, thick()).line), 2.0 * 50.0 * 10.0);
}
