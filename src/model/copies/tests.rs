#![allow(clippy::unwrap_used)]
use super::*;

const FRAME: MaskVector = MaskVector::new(1920.0, 1080.0);

fn number(copies: &Copies, knob: CopiesKnob) -> f32 {
    copies.number_at(knob, Time::ZERO)
}

/// Порядок имён в коде и в описании один: иначе ручка читала бы чужое значение.
#[test]
fn every_knob_reads_its_own_description() {
    for (knob, name) in [
        (CopiesKnob::Arrange, "arrange"),
        (CopiesKnob::Spacing, "spacing"),
        (CopiesKnob::Along, "along"),
        (CopiesKnob::EachShift, "each_shift"),
        (CopiesKnob::NextOpacity, "next_opacity"),
        (CopiesKnob::Seed, "seed"),
    ] {
        assert_eq!(knob.id().as_str(), name);
    }
    assert_eq!(CopiesKnob::all().len(), CopiesKnob::Seed as usize + 1);
    let label = CopiesKnob::label(CopiesKnob::NextTurn.id());
    assert_eq!(label.as_deref(), Some("Copies: Turn, each next one"));
}

/// Стена сразу помещается в кадр: мелкая фигура — сеткой, длинный титр — столбцом, видео — экранами.
#[test]
fn fresh_wall_fits_the_frame() {
    let shape = Copies::fitting(MaskVector::new(160.0, 160.0), FRAME);
    assert_eq!(number(&shape, CopiesKnob::Columns), 5.0);
    assert_eq!(number(&shape, CopiesKnob::Rows), 3.0);
    assert_eq!(shape.vector_at(CopiesKnob::Spacing, Time::ZERO).x, 200.0);
    let title = Copies::fitting(MaskVector::new(900.0, 100.0), FRAME);
    assert_eq!(number(&title, CopiesKnob::Columns), 1.0);
    assert_eq!(number(&title, CopiesKnob::Rows), 3.0);
    let video = Copies::fitting(FRAME, FRAME);
    assert_eq!(number(&video, CopiesKnob::Columns), 3.0);
    let step = video.vector_at(CopiesKnob::Spacing, Time::ZERO);
    let own = FRAME.x * number(&video, CopiesKnob::EachSize) / 100.0;
    assert!(step.x * 2.0 + own <= FRAME.x, "{step:?} {own}");
    assert!(own < step.x, "экраны не налезают друг на друга");
    // Пустая картинка не ломает счёт.
    assert_eq!(Copies::fitting(MaskVector::ZERO, FRAME), Copies::default());
}

#[test]
fn only_the_knobs_of_the_chosen_arrangement_are_shown() {
    let mut copies = Copies::default();
    let has = |copies: &Copies, knob: CopiesKnob| {
        let shown = copies.shown_knobs(Time::ZERO);
        shown.iter().any(|shown| shown.id() == knob.id())
    };
    assert!(has(&copies, CopiesKnob::Columns) && !has(&copies, CopiesKnob::Radius));
    let circle = KnobValue::Choice(Id::new("circle").unwrap());
    copies.set_constant(CopiesKnob::Arrange.id(), &circle);
    assert_eq!(copies.arrange_at(Time::ZERO), CopiesArrange::Circle);
    assert!(!has(&copies, CopiesKnob::Columns) && has(&copies, CopiesKnob::Radius));
}

#[test]
fn silly_values_from_a_file_are_clamped_or_dropped() {
    let saved = KnobValues::from([
        (CopiesKnob::Columns.id(), KnobValue::Number(1e9)),
        (CopiesKnob::Rows.id(), KnobValue::Number(f32::NAN)),
        (Id::new("stranger").unwrap(), KnobValue::Number(1.0)),
    ]);
    let copies = Copies::restored(&saved, KnobKeyframes::default(), Vec::new());
    assert_eq!(number(&copies, CopiesKnob::Columns), 1000.0);
    assert_eq!(number(&copies, CopiesKnob::Rows), 3.0);
    assert_eq!(copies.values().len(), 1);
}
