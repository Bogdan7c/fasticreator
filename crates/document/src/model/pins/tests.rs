use super::*;
use crate::model::ids::IdAllocator;

fn at(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

fn pull(pins: &mut Pins, pin: PinNumber, shift: MaskVector) {
    pins.set_constant(PinKnob::Shift(pin).id(), &shift.into());
}

#[test]
fn every_knob_has_its_own_name() {
    let pin = PinNumber::new(12).unwrap();
    for knob in PinKnob::of(pin).into_iter().chain(PinKnob::COMMON) {
        assert_eq!(PinKnob::from_id(knob.id()), Some(knob));
    }
    for wrong in ["pin-0", "pin-03", "pin-2-tail", "pin-", "width"] {
        assert_eq!(PinKnob::from_id(Id::new(wrong).unwrap()), None, "{wrong}");
    }
}

/// Номер удалённой посередине не занимают, ключи и значения уходят вместе с ней.
#[test]
fn a_removed_pin_takes_its_knobs_along() {
    let (mut pins, mut ids) = (Pins::default(), IdAllocator::default());
    let first = pins.add(ids.pin(), at(0.0, 0.0), Time::ZERO).unwrap();
    let second = pins.add(ids.pin(), at(10.0, 0.0), Time::ZERO).unwrap();
    pull(&mut pins, first, at(5.0, 5.0));
    let shift = PinKnob::Shift(first).id();
    pins.upsert_key(shift, Time::ZERO, &at(1.0, 1.0).into())
        .unwrap();
    assert!(pins.remove(first));
    assert!(pins.values().is_empty() && !pins.keyframes().is_animated());
    assert_eq!(pins.numbers().collect::<Vec<_>>(), [second]);
    assert_eq!(pins.value_at(shift, Time::ZERO), None);
    let third = pins.add(ids.pin(), at(20.0, 0.0), Time::ZERO).unwrap();
    assert_eq!((third.value(), pins.pin_label(third)), (3, 3));
    pins.set_constant(PinKnob::Stiffness.id(), &90.0.into());
    assert!(pins.remove(second) && pins.remove(third));
    assert_eq!(pins, Pins::default(), "без булавок не остаётся ничего");
}

/// На согнутой картинке новая булавка встаёт под указатель, а место на картинке находит сама.
#[test]
fn a_pin_on_a_bent_picture_finds_its_place() {
    let (mut pins, mut ids) = (Pins::default(), IdAllocator::default());
    let only = pins.add(ids.pin(), at(0.0, 0.0), Time::ZERO).unwrap();
    pull(&mut pins, only, at(30.0, 0.0));
    let turned = PinKnob::Turn(only).id();
    pins.set_constant(turned, &90.0.into());
    let next = pins.add(ids.pin(), at(30.0, 40.0), Time::ZERO).unwrap();
    let place = pins.places_at(Time::ZERO)[1];
    assert_eq!((place.number, place.place), (next, at(30.0, 40.0)));
    // Картинка уехала вправо и повернулась по часовой: низ её — это бывший правый край.
    let miss = place.rest.minus(at(40.0, 0.0)).length();
    assert!(miss < 0.01, "{:?}", place.rest);
}

#[test]
fn there_is_an_end_to_pins() {
    let (mut pins, mut ids) = (Pins::default(), IdAllocator::default());
    for number in 0..MOST_PINS {
        assert!(
            pins.add(ids.pin(), at(number as f32, 0.0), Time::ZERO)
                .is_some()
        );
    }
    assert_eq!(pins.add(ids.pin(), at(0.0, 9.0), Time::ZERO), None);
    assert_eq!(pins.numbers().count(), MOST_PINS);
}

/// Ключи зовут булавку номером проекта, а человек видит короткую подпись: она идёт подряд внутри клипа.
#[test]
fn a_pin_is_shown_by_its_label() {
    let mut pins = Pins::default();
    let [first, second, third] = [57, 90, 4711].map(PinNumber::issued);
    pins.add(first, at(0.0, 0.0), Time::ZERO).unwrap();
    pins.add(second, at(10.0, 0.0), Time::ZERO).unwrap();
    assert!(pins.remove(first));
    pins.add(third, at(20.0, 0.0), Time::ZERO).unwrap();
    let names: Vec<_> = pins.numbers().map(|pin| pins.pin_name(pin)).collect();
    assert_eq!(names, ["Pin 2", "Pin 3"]);
    let label = pins.knob_label(PinKnob::Turn(third).id());
    assert_eq!(label.as_deref(), Some("Pin 3: Turn"));
}
