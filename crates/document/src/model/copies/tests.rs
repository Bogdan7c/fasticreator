#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::ids::IdAllocator;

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
    let label = Copies::default().knob_label(CopiesKnob::NextTurn.id());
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
    let copies = Copies::restored(&saved, KnobKeyframes::default(), Vec::new(), []);
    assert_eq!(number(&copies, CopiesKnob::Columns), 1000.0);
    assert_eq!(number(&copies, CopiesKnob::Rows), 3.0);
    assert_eq!(copies.values().len(), 1);
}

/// Описание зоны читается в том же порядке, а у имён ручек один вид: чужая запись номера не проходит.
#[test]
fn a_zone_knob_is_known_by_its_name() {
    let zone = ZoneNumber::new(12).unwrap();
    assert_eq!(ZoneKnob::Soft.id(zone).as_str(), "zone-12-soft");
    for knob in ZoneKnob::ALL {
        assert_eq!(ZoneKnob::from_id(knob.id(zone)), Some((zone, knob)));
    }
    assert_eq!(ZoneKnob::Color.knob().id().as_str(), "color");
    for stranger in ["zone-012-soft", "zone-0-soft", "zone-1-nothing", "columns"] {
        assert_eq!(
            ZoneKnob::from_id(Id::new(stranger).unwrap()),
            None,
            "{stranger}"
        );
    }
}

/// Ключи зовут зону номером проекта, а человек видит короткую подпись: она идёт подряд внутри клипа.
#[test]
fn a_zone_is_shown_by_its_label() {
    let mut copies = Copies::default();
    let [first, second, third] = [57, 90, 4711].map(ZoneNumber::issued);
    copies.add_zone(first, MaskVector::ZERO, 10.0).unwrap();
    copies.add_zone(second, MaskVector::ZERO, 10.0).unwrap();
    assert!(copies.remove_zone(first));
    copies.add_zone(third, MaskVector::ZERO, 10.0).unwrap();
    let names: Vec<_> = copies.zones().map(|zone| copies.zone_name(zone)).collect();
    assert_eq!(names, ["Zone 2", "Zone 3"]);
    let label = copies.knob_label(ZoneKnob::Size.id(third));
    assert_eq!(label.as_deref(), Some("Zone 3: Size"));
}

/// Зона появляется со своим местом, уходит вместе с ключами, а номера соседних не меняются.
#[test]
fn a_zone_leaves_with_its_keys() {
    let (mut copies, mut ids) = (Copies::default(), IdAllocator::default());
    let place = MaskVector::new(10.4, 20.0);
    let first = copies.add_zone(ids.zone(), place, 99.7).unwrap();
    let second = copies.add_zone(ids.zone(), MaskVector::ZERO, 50.0);
    let second = second.unwrap();
    let place = copies.zones_at(Time::ZERO)[0];
    assert_eq!(place.place, MaskVector::new(10.0, 20.0));
    assert_eq!(place.shape, ZoneShape::Circle { radius: 100.0 });
    let size = |zone| ZoneKnob::Size.id(zone);
    for zone in [first, second] {
        copies
            .upsert_key(size(zone), Time::ZERO, &KnobValue::Number(250.0))
            .unwrap();
    }
    assert!(copies.remove_zone(first));
    assert!(!copies.remove_zone(first), "второй раз убирать нечего");
    assert_eq!(copies.constant(size(first)), None);
    assert!(copies.keyframes().track(size(first)).is_none());
    assert_eq!(copies.zones().collect::<Vec<_>>(), [second]);
    assert_eq!(copies.zones_at(Time::ZERO)[0].size, 2.5);
    let third = copies.add_zone(ids.zone(), MaskVector::ZERO, 50.0).unwrap();
    assert_eq!((third.value(), copies.zone_label(third)), (3, 3));
}

/// Ширина нужна прямоугольнику, радиус — кругу, цвет — только тому, кто красит. Больше предела зон не бывает.
#[test]
fn a_zone_shows_only_what_it_uses() {
    let (mut copies, mut ids) = (Copies::default(), IdAllocator::default());
    let zone = copies.add_zone(ids.zone(), MaskVector::ZERO, 100.0);
    let zone = zone.unwrap();
    let shows = |copies: &Copies, knob: ZoneKnob| {
        let shown = copies.zone_knobs(zone, Time::ZERO);
        shown.iter().any(|shown| shown.id() == knob.id(zone))
    };
    assert!(shows(&copies, ZoneKnob::Radius) && !shows(&copies, ZoneKnob::Sides));
    assert!(!shows(&copies, ZoneKnob::Color));
    let as_box = KnobValue::Choice(Id::new("box").unwrap());
    copies.set_constant(ZoneKnob::Shape.id(zone), &as_box);
    copies.set_constant(ZoneKnob::Recolor.id(zone), &KnobValue::Flag(true));
    assert!(!shows(&copies, ZoneKnob::Radius) && shows(&copies, ZoneKnob::Sides));
    assert!(shows(&copies, ZoneKnob::Color));
    let square = copies.zones_at(Time::ZERO)[0];
    assert_eq!(square.reach(), MaskVector::new(100.0, 100.0));
    assert!(square.color.is_some());
    while copies.add_zone(ids.zone(), MaskVector::ZERO, 1.0).is_some() {}
    assert_eq!(copies.zones().count(), MOST_ZONES);
    let endless = MaskVector::new(f32::NAN, 0.0);
    assert_eq!(Copies::default().add_zone(ids.zone(), endless, 1.0), None);
}
