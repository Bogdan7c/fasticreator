use super::*;
use crate::model::{keyframe::EasingPreset, mask::ContourPoint};
use property::Interpolation;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Ручка, которую программа зовёт по имени, действительно описана, а описанная — действительно читается.
#[test]
fn every_described_knob_has_a_name_the_program_knows() {
    let named: Vec<&str> = (0..).map_while(look::known).map(|id| id.as_str()).collect();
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
        shape
            .form_at(Time::ZERO, MaskVector::ZERO, &EndShifts::default())
            .figure,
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
            "form",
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
        let area = |pivot| bar.area_at(at, pivot, &EndShifts::default());
        let edge = area(bottom).center.y + area(bottom).size.y / 2.0;
        assert!((edge - 50.0).abs() < 1e-3, "низ стоит: {edge}");
        assert_eq!(area(MaskVector::ZERO).center, MaskVector::ZERO);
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
    assert_eq!(large.own_area().size, MaskVector::new(960.0, 540.0));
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

/// Линия стала стрелкой: нетронутый конец получил остриё, а свой — остался своим.
#[test]
fn a_line_that_becomes_an_arrow_gets_a_tip() {
    let choice = |name| KnobValue::Choice(Id::new(name).unwrap());
    let tip = ShapeKnob::TipEnd.id();
    let mut line = Shape::new(ShapeKind::Line);
    line.edit(ShapeEdit::Become(ShapeKind::Arrow));
    assert_eq!(line.constant(tip), Some(&choice("arrow")));
    line.edit(ShapeEdit::Become(ShapeKind::Line));
    assert_eq!(line.constant(tip), Some(&choice("none")));
    line.set_constant(tip, &choice("dot"));
    line.edit(ShapeEdit::Become(ShapeKind::Arrow));
    assert_eq!(line.constant(tip), Some(&choice("dot")));
    let relatives: Vec<_> = ShapeKind::Arrow.relatives().collect();
    assert_eq!(relatives, [ShapeKind::Line, ShapeKind::Arrow]);
}

/// У линии на виду цвет, толщина и прорисовка; остальное лежит под «More».
#[test]
fn a_line_shows_little_at_first() {
    let arrow = Shape::new(ShapeKind::Arrow);
    let shown = arrow.shown_knobs(Time::ZERO).into_iter();
    let first: Vec<_> = shown
        .filter(|knob| knob.group().is_none())
        .map(|knob| knob.name())
        .collect();
    assert_eq!(first, ["Color", "Width", "Draw on"]);
}

/// Сброс возвращает вид, но не место: концы и точки поставила рука.
#[test]
fn a_reset_keeps_the_line_where_it_was_drawn() {
    let frame = FrameSize::new(1920, 1080).unwrap();
    let (from, to) = (MaskVector::new(-10.0, 0.0), MaskVector::new(300.0, 40.0));
    let mut line = Shape::between(ShapeKind::Arrow, frame, from, to);
    line.set_constant(ShapeKnob::OutlineWidth.id(), &40.0.into());
    line.edit(ShapeEdit::Reset);
    assert_eq!(line.end_at(LineEnd::Finish, Time::ZERO), to);
    assert_eq!(
        line.constant(ShapeKnob::OutlineWidth.id()),
        Some(&10.0.into())
    );
    let mut path = Shape::new(ShapeKind::Path);
    let own = PenPath::new(vec![Default::default(); 3]).unwrap();
    path = path.with_path(&own);
    path.edit(ShapeEdit::Reset);
    assert_eq!(path.path(), Some(own));
}

#[test]
fn a_pen_path_grows_by_points_and_keeps_its_course() {
    let path = Shape::new(ShapeKind::Path).path().unwrap();
    let longer = path.with_point_on_side(0, 0.5).unwrap();
    assert_eq!(longer.points().len(), 4);
    let ends = |path: &PenPath| {
        let course = path.course(false, 0.1);
        (course[0], *course.last().unwrap())
    };
    assert_eq!(ends(&path), ends(&longer));
    assert_eq!(longer.without_point(1).unwrap().points().len(), 3);
    let short = PenPath::new(path.points()[..2].to_vec()).unwrap();
    assert_eq!(short.without_point(0), None, "из одной точки линии нет");
}

/// Точку пути зовут по номеру. Под тем же номером она та же, пока соседей не убрали, не вставили и не поставили на её место.
#[test]
fn a_point_is_the_same_until_a_neighbour_takes_its_number() {
    let path = Shape::new(ShapeKind::Path).path().unwrap();
    assert!(path.keeps_point(&path, 1));
    let aside = |index: usize| {
        let mut point = path.points()[index];
        point.position = point.position.plus(MaskVector::new(7.0, 3.0));
        path.with_changed_point(index, point).unwrap()
    };
    assert!(aside(1).keeps_point(&path, 1), "точку сдвинули");
    assert!(aside(0).keeps_point(&path, 1), "сдвинули соседнюю");
    let grown = MaskVector::new(2.0, 2.0);
    let larger = path.placed(|place| place.times(2.0), grown);
    assert!(larger.keeps_point(&path, 1), "фигуру растянули");

    let longer = path.with_point_on_side(0, 0.5).unwrap();
    assert!(!longer.keeps_point(&path, 1));
    assert!(!longer.without_point(0).unwrap().keeps_point(&longer, 1));
    let mut swapped = path.points().to_vec();
    swapped.swap(0, 1);
    let swapped = PenPath::new(swapped).unwrap();
    assert!(!swapped.keeps_point(&path, 1), "точки поменяли местами");
    assert!(!path.keeps_point(&path, 9));

    // Две точки на одном месте различить нечем: уехала одна — под номером может стоять другая.
    let [one, two] = [path.points()[0], path.points()[1]];
    let pair = PenPath::new(vec![one, one, two]).unwrap();
    assert!(pair.keeps_point(&pair, 0));
    let rolled = PenPath::new(vec![one, two, one]).unwrap();
    assert!(!rolled.keeps_point(&pair, 0), "двойник переехал");
}

fn named(name: &str) -> KnobValue {
    KnobValue::Form(Form::Named(Id::new(name).unwrap()))
}

/// Круг со временем становится звездой: у каждого вида свои ручки, и показывают ручки ближнего.
#[test]
fn a_kind_takes_keys() {
    let mut shape = Shape::new(ShapeKind::Ellipse);
    let form = ShapeKnob::Form.id();
    shape
        .upsert_key(form, Time::ZERO, &named("ellipse"))
        .unwrap();
    shape.upsert_key(form, secs(2.0), &named("star")).unwrap();
    let ease = TrackEdit::Ease {
        at: Time::ZERO,
        easing: EasingPreset::Linear.easing(),
    };
    shape.change_track(form, ease).unwrap();
    assert_eq!(shape.kinds(), [ShapeKind::Ellipse, ShapeKind::Star]);
    let has_tips = |at| {
        shape
            .shown_knobs(secs(at))
            .iter()
            .any(|knob| knob.id() == ShapeKnob::Tips.id())
    };
    assert_eq!(
        [0.0, 0.9, 1.1, 2.0].map(has_tips),
        [false, false, true, true]
    );
    assert_eq!(
        shape.value_at(ShapeKnob::Tips.id(), Time::ZERO),
        Some(5.0.into())
    );
    let figure = |at| {
        let still = EndShifts::default();
        shape.form_at(secs(at), MaskVector::ZERO, &still).figure
    };
    assert!(matches!(figure(0.0), figures::Figure::Ellipse { .. }));
    assert!(matches!(figure(1.0), figures::Figure::Between(_)));
    assert!(matches!(figure(2.0), figures::Figure::Star { .. }));
    // Линией круг не станет, а плашке по тексту звезда не подходит.
    assert!(shape.upsert_key(form, secs(1.0), &named("arrow")).is_err());
    let wrapping = shape.clone().with_wraps(vec![vec![ClipId::from_value(7)]]);
    assert!(wrapping.wraps().is_empty());
    // Остановленная фигура остаётся на полпути.
    shape.freeze_at(secs(1.0));
    assert!(!shape.changes_over_time());
    assert!(matches!(
        shape
            .form_at(Time::ZERO, MaskVector::ZERO, &EndShifts::default())
            .figure,
        figures::Figure::Between(_)
    ));
    shape.edit(ShapeEdit::Become(ShapeKind::Polygon));
    assert_eq!(shape.constant(form), Some(&named("polygon")));
}

/// Точки пути идут от ключа к ключу. Между путями с разным числом точек браться не за что, но рамка есть.
#[test]
fn a_path_takes_keys() {
    let path = |points: &[(f32, f32)]| {
        let points = points
            .iter()
            .map(|(x, y)| ContourPoint::corner(MaskVector::new(*x, *y)));
        PenPath::new(points.collect()).unwrap()
    };
    let form = ShapeKnob::Form.id();
    let mut shape = Shape::new(ShapeKind::Path).with_path(&path(&[(0.0, 0.0), (100.0, 0.0)]));
    let key = |shape: &mut Shape, at, points: &PenPath| {
        shape
            .upsert_key(form, secs(at), &KnobValue::Form(points.form()))
            .unwrap();
        let ease = TrackEdit::Ease {
            at: secs(at),
            easing: EasingPreset::Linear.easing(),
        };
        shape.change_track(form, ease).unwrap();
    };
    key(&mut shape, 0.0, &path(&[(0.0, 0.0), (100.0, 0.0)]));
    key(&mut shape, 2.0, &path(&[(0.0, 0.0), (100.0, 80.0)]));
    key(
        &mut shape,
        4.0,
        &path(&[(0.0, 0.0), (50.0, 0.0), (100.0, 0.0)]),
    );
    let last = |at| {
        shape
            .path_at(secs(at))
            .map(|path| path.points().last().unwrap().position)
    };
    assert_eq!(last(1.0), Some(MaskVector::new(100.0, 40.0)));
    assert_eq!(last(3.0), None);
    let area = |shape: &Shape, at| shape.area_at(secs(at), MaskVector::ZERO, &EndShifts::default());
    assert_eq!(area(&shape, 3.0).size.y, 40.0);
    // Растягивая путь, растягивают все его ключи.
    let grown = MaskVector::new(2.0, 2.0);
    shape.change_paths(|path| path.placed(|place| place.times(2.0), grown));
    assert_eq!(area(&shape, 2.0).size, MaskVector::new(200.0, 160.0));
    assert_eq!(area(&shape, 3.0).size.y, 80.0);
}
