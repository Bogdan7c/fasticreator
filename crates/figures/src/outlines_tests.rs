use crate::{Canvas, Figure, Knot, Outlines, Piece, Rule, Track, trace};

fn square(left: f64, side: f64, is_reversed: bool) -> Track {
    let mut corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]].map(|[x, y]| Knot {
        at: [left + x, left + y],
        ..Knot::default()
    });
    if is_reversed {
        corners.reverse();
    }
    Track {
        knots: corners.into(),
        is_closed: true,
    }
}

fn area(pieces: Vec<Piece>, grown: f64) -> f64 {
    let (outlines, _) = Outlines::centered(pieces).unwrap();
    let size = outlines.size().map(|side| side * grown);
    let canvas = Canvas {
        center: [0.0; 2],
        scale: 1.0,
    };
    let traced = trace(&Figure::Outlines(outlines), size, None, canvas);
    let doubled: f64 = traced
        .fill
        .0
        .iter()
        .map(|[x0, y0, x1, y1]| f64::from(x0 * y1 - x1 * y0))
        .sum();
    (doubled / 2.0).abs()
}

fn piece(tracks: Vec<Track>, rule: Rule) -> Piece {
    Piece { tracks, rule }
}

/// Дырка есть и по обходу, и через раз, а два куска рядом друг друга не вырезают.
#[test]
fn holes_follow_the_rule_of_their_own_piece() {
    let hole = |is_reversed| vec![square(0.0, 10.0, false), square(2.0, 4.0, is_reversed)];
    assert!((area(vec![piece(hole(true), Rule::Winding)], 1.0) - 84.0).abs() < 0.1);
    assert!((area(vec![piece(hole(false), Rule::Winding)], 1.0) - 100.0).abs() < 0.1);
    assert!((area(vec![piece(hole(false), Rule::EvenOdd)], 1.0) - 84.0).abs() < 0.1);
    let apart = vec![
        piece(vec![square(0.0, 10.0, false)], Rule::EvenOdd),
        piece(vec![square(2.0, 4.0, true)], Rule::EvenOdd),
    ];
    assert!((area(apart, 1.0) - 100.0).abs() < 0.1);
}

/// Середина контуров — в нуле, а растянутые вдвое они вчетверо больше.
#[test]
fn outlines_are_centered_and_stretched() {
    let pieces = vec![piece(vec![square(30.0, 10.0, false)], Rule::Winding)];
    let (outlines, middle) = Outlines::centered(pieces.clone()).unwrap();
    assert_eq!((middle, outlines.size()), ([35.0; 2], [10.0; 2]));
    let kept = Outlines::restored(outlines.pieces().to_vec()).unwrap();
    assert_eq!(kept, outlines);
    assert!((area(pieces, 2.0) - 400.0).abs() < 0.1);
}

/// Прямая черта высоты не имеет, но нарисоваться должна. Из не-чисел рисунка не выйдет.
#[test]
fn a_flat_line_is_drawn_and_nonsense_is_not() {
    let line = |to: f64| Track {
        knots: [[0.0, 5.0], [to, 5.0]]
            .map(|at| Knot {
                at,
                ..Knot::default()
            })
            .into(),
        is_closed: false,
    };
    let (flat, _) = Outlines::centered(vec![piece(vec![line(20.0)], Rule::Winding)]).unwrap();
    let canvas = Canvas {
        center: [0.0; 2],
        scale: 1.0,
    };
    let pen = crate::Line {
        width: 4.0,
        ..crate::Line::default()
    };
    let traced = trace(&Figure::Outlines(flat), [40.0, 0.0], Some(&pen), canvas);
    let [left, top, right, bottom] = traced.bounds().unwrap();
    assert!((right - left - 40.0).abs() < 0.1 && (bottom - top - 4.0).abs() < 0.1);
    let broken = vec![piece(vec![line(f64::NAN)], Rule::Winding)];
    assert!(Outlines::centered(broken).is_none());
    assert!(Outlines::centered(Vec::new()).is_none());
}
