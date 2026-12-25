use super::*;
use crate::model::keyframe::EasingPreset;
use property::Interpolation;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Ручка, которую программа зовёт по имени, действительно описана, а описанная — действительно читается.
#[test]
fn every_described_knob_has_a_name_the_program_knows() {
    let named: Vec<&str> = (0..25).map(|index| look::known(index).as_str()).collect();
    let mut described: Vec<&str> = ShapeKind::ALL
        .iter()
        .flat_map(|kind| kind.knobs())
        .map(|knob| knob.id().as_str())
        .collect();
    described.sort_unstable();
    described.dedup();
    let mut expected = named.clone();
    expected.sort_unstable();
    assert_eq!(described, expected);
    for kind in ShapeKind::ALL {
        assert_eq!(ShapeKind::from_key(kind.key()), Some(kind));
        let mut names: Vec<_> = kind.knobs().iter().map(Knob::id).collect();
        names.sort_unstable();
        let all = names.len();
        names.dedup();
        assert_eq!(names.len(), all, "{kind:?}: имена не повторяются");
        assert!(
            kind.knobs()
                .iter()
                .all(|knob| knob.interpolation() != Interpolation::Never)
        );
    }
}

/// Фигуру сменили на другую и обратно: своё и общее вернулось.
#[test]
fn another_kind_keeps_what_both_have() {
    let mut shape = Shape::new(ShapeKind::Rectangle);
    let (color, corners) = (ShapeKnob::FillColor.id(), ShapeKnob::CornerRadii.id());
    let blue = KnobValue::Color([0.0, 0.0, 1.0, 1.0]);
    shape.set_constant(color, &blue);
    shape.set_constant(corners, &KnobValue::Vector4([1.0, 2.0, 3.0, 4.0]));
    shape.edit(ShapeEdit::Become(ShapeKind::Star));
    assert_eq!(shape.constant(color), Some(&blue));
    assert_eq!(shape.constant(corners), None, "у звезды такой ручки нет");
    assert!(matches!(
        shape.form_at(Time::ZERO).figure,
        figures::Figure::Star { tips: 5, .. }
    ));
    shape.edit(ShapeEdit::Become(ShapeKind::Rectangle));
    assert_eq!(
        shape.constant(corners),
        Some(&KnobValue::Vector4([1.0, 2.0, 3.0, 4.0]))
    );
}

#[test]
fn only_knobs_that_matter_are_shown() {
    let mut shape = Shape::new(ShapeKind::Rectangle);
    let shown = |shape: &Shape| -> Vec<&'static str> {
        let knobs = shape.shown_knobs(Time::ZERO).into_iter();
        knobs.map(|knob| knob.id().as_str()).collect()
    };
    assert_eq!(
        shown(&shape),
        [
            "fill",
            "fill_color",
            "width",
            "height",
            "each_corner",
            "corners",
            "outline"
        ]
    );
    shape.set_constant(ShapeKnob::Outline.id(), &KnobValue::Flag(true));
    assert!(shown(&shape).contains(&"outline_width"));
    let gradient = KnobValue::Choice(Id::new("gradient").unwrap());
    shape.set_constant(ShapeKnob::Fill.id(), &gradient);
    assert!(shown(&shape).contains(&"gradient_angle"));
    assert!(!shown(&shape).contains(&"fill_color"));
}

/// Столбик с точкой вращения внизу растёт вверх, а с точкой посередине — в обе стороны.
#[test]
fn a_shape_grows_away_from_its_pivot() {
    let mut bar = Shape::new(ShapeKind::Rectangle);
    let height = ShapeKnob::Height.id();
    bar.set_constant(height, &100.0.into());
    bar.upsert_key(height, Time::ZERO, &100.0.into()).unwrap();
    bar.upsert_key(height, secs(1.0), &300.0.into()).unwrap();
    let linear = EasingPreset::Linear.easing();
    bar.change_track(
        height,
        TrackEdit::Ease {
            at: Time::ZERO,
            easing: linear,
        },
    )
    .unwrap();
    let bottom = MaskVector::new(0.0, 50.0);
    for at in [0.0, 0.5, 1.0] {
        let at = secs(at);
        let edge = bar.shift_at(at, bottom).y + bar.size_at(at).y / 2.0;
        assert!((edge - 50.0).abs() < 1e-3, "низ стоит: {edge}");
        assert_eq!(bar.shift_at(at, MaskVector::ZERO), MaskVector::ZERO);
    }
}

/// В кадре 4K новая фигура занимает столько же места, сколько в 1080p.
#[test]
fn a_new_shape_fits_its_frame() {
    let of = |width, height| {
        let frame = FrameSize::new(width, height).unwrap();
        Shape::fitting(ShapeKind::Callout, frame)
    };
    assert_eq!(of(1920, 1080), Shape::new(ShapeKind::Callout));
    let large = of(3840, 2160);
    assert_eq!(large.size_at(Time::ZERO), MaskVector::new(960.0, 540.0));
    assert_eq!(
        large.constant(ShapeKnob::Tail.id()),
        Some(&KnobValue::Vector2([-280.0, 460.0]))
    );
    assert_eq!(
        of(1080, 1920),
        Shape::new(ShapeKind::Callout),
        "вертикальный кадр"
    );
}
