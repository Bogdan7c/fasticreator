use super::*;
use crate::model::{
    ids::MotionId,
    motion::{Edge, Motion, MovePreset, Subject, seconds_of},
};

fn drawing(edge: Edge, change: impl FnOnce(&mut Movement)) -> ClipMotions {
    let mut movement = MovePreset::Draw.movement(Subject::Graphic);
    movement.duration = seconds_of(1.0);
    movement.overlap = 0.0;
    movement.easing = crate::model::keyframe::EasingPreset::Linear.easing();
    change(&mut movement);
    let kind = MotionKind::Move { edge, movement };
    ClipMotions::new(vec![Motion::new(MotionId::from_value(1), kind)])
}

fn at(motions: &ClipMotions, seconds: f64, parts: usize) -> Vec<Sketch> {
    motions.sketches_at(seconds_of(seconds), seconds_of(4.0), parts)
}

/// Сначала линии, потом заливка, а в конце — рисунок как есть, без вспомогательных линий.
#[test]
fn lines_come_first_and_the_fill_follows() {
    let motions = drawing(Edge::In, |movement| movement.unit = TextUnit::Whole);
    let early = at(&motions, 0.3, 2);
    assert_eq!(early[0], early[1], "вместе — значит одинаково");
    assert!((early[0].line - 0.5).abs() < 1e-3 && early[0].fill == 0.0);
    assert_eq!(early[0].pen, Some(4.0));
    let late = at(&motions, 0.8, 1)[0];
    assert!(late.line == 1.0 && (late.fill - 0.5).abs() < 1e-3);
    assert_eq!(at(&motions, 1.5, 1), [Sketch::WHOLE]);
}

/// По очереди вторая деталь ждёт первую.
#[test]
fn parts_are_drawn_in_turn() {
    let motions = drawing(Edge::In, |_| {});
    let sketches = at(&motions, 0.4, 2);
    assert!(sketches[0].line == 1.0 && sketches[0].fill > 0.4);
    assert_eq!((sketches[1].line, sketches[1].fill), (0.0, 0.0));
    assert_eq!(at(&motions, 2.0, 2), [Sketch::WHOLE; 2]);
}

/// «Одни линии» держатся весь клип, а уход стирает их.
#[test]
fn lines_only_stay_without_the_fill() {
    let motions = drawing(Edge::Out, |movement| {
        movement.unit = TextUnit::Whole;
        movement.draw.leaves = Leaves::Lines;
    });
    let middle = at(&motions, 2.0, 1)[0];
    assert_eq!(
        (middle.line, middle.fill, middle.pen),
        (1.0, 0.0, Some(4.0))
    );
    let leaving = at(&motions, 3.5, 1)[0];
    assert!((leaving.line - 0.5).abs() < 1e-3);
}

/// Крайние значения ручки не ломают счёт.
#[test]
fn the_ends_of_the_fill_knob_are_sound() {
    for (fill_from, middle_fill) in [(0.0, 0.5), (100.0, 0.0)] {
        let motions = drawing(Edge::In, |movement| {
            movement.unit = TextUnit::Whole;
            movement.draw.fill_from = fill_from;
        });
        let sketch = at(&motions, 0.5, 1)[0];
        assert!((sketch.fill - middle_fill).abs() < 1e-3, "{sketch:?}");
        assert!(sketch.line.is_finite());
        assert_eq!(at(&motions, 1.0, 1), [Sketch::WHOLE]);
    }
    assert!(at(&drawing(Edge::In, |_| {}), 0.5, 0).is_empty());
}
