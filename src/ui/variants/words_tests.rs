//! Таблица: что пришло от сравнения и что прочтёт человек. Записи те же, какие отдаёт ядро.
use super::*;
use crate::model::{
    difference::DocumentObject,
    dispute::named_parts,
    ids::{ClipId, CompoundId, EffectId, InstrumentId, MarkerId, MediaId, PatternId, TrackId},
    keyframe::StyleParameter,
    knobs,
    text::TextParameter,
    time::Time,
};
use serde_json::json;

const PLACE: Part = Part::Named("place");

fn style(id: Id) -> Option<&'static Knob> {
    if id == knobs::POSITION.id() {
        return Some(&*knobs::POSITION);
    }
    let mut all = StyleParameter::ALL.into_iter();
    let own = all.find(|own| own.described().knob().id() == id)?;
    Some(own.described().knob())
}

fn text(id: Id) -> Option<&'static Knob> {
    let parameter = TextParameter::from_key(id.as_str())?;
    Some(parameter.described().knob())
}

fn blur(id: Id) -> Option<&'static Knob> {
    let mut effects = effect_catalog::built_in::effects().iter();
    let effect = effects.find(|effect| effect.id().as_str() == "gaussian_blur")?;
    effect.knobs().iter().find(|knob| knob.id() == id)
}

fn knob_part(name: &str) -> Part {
    Part::Knob("", Id::new(name).unwrap())
}

fn told(part: Part, knobs: &dyn Fn(Id) -> Option<&'static Knob>, was: Value, now: Value) -> String {
    // `null` в таблице — «этого там нет».
    let there = |value: &Value| !value.is_null();
    let was = Some(&was).filter(|value| there(value));
    let now = Some(&now).filter(|value| there(value));
    let knobs = |id| knobs(id);
    let subject = Subject {
        part,
        knobs: &knobs,
    };
    change(subject, was, now)
}

fn standing(start: &str, end: &str) -> Value {
    json!({
        "motion": "forward", "source_start": "0s", "speed": { "speed": "1" }, "stream": "video",
        "timeline": { "start": start, "end": end }, "track": "track:1",
    })
}

fn with(mut place: Value, field: &str, value: Value) -> Value {
    place[field] = value;
    place
}

#[test]
fn a_place_is_told_by_what_the_hand_did() {
    let stood = || standing("1s", "4s");
    for (now, expected) in [
        (standing("0.6s", "3.6s"), "0.4 s earlier"),
        (standing("61001/30000s", "151001/30000s"), "1.03 s later"),
        (standing("2s", "4s"), "starts 1 s later"),
        (standing("1s", "2.5s"), "ends 1.5 s earlier"),
        (standing("0s", "5s"), "starts 1 s earlier, ends 1 s later"),
        (standing("66s", "69s"), "1:05 later"),
        (with(stood(), "track", json!("track:3")), "on another track"),
        (
            with(standing("1s", "2.5s"), "speed", json!({ "speed": "2" })),
            "speed 1× → 2×",
        ),
        (with(stood(), "motion", json!("reverse")), "plays backwards"),
        (
            with(stood(), "source_start", json!("3s")),
            "shows another part of the file",
        ),
        (stood(), "changed"),
    ] {
        assert_eq!(told(PLACE, &style, stood(), now), expected);
    }
}

#[test]
fn a_knob_is_told_by_its_description() {
    let volume = |percent: f64| json!({ "look.volume": percent });
    for (name, was, now, expected) in [
        (
            "volume",
            volume(100.0),
            volume(50.0),
            "volume 0.0 → −6.0 dB",
        ),
        (
            "volume",
            volume(100.0),
            volume(0.0),
            "volume 0.0 dB → silent",
        ),
        (
            "opacity",
            json!({ "look.opacity": 100.0 }),
            json!({ "look.opacity": 80.0 }),
            "opacity 100% → 80%",
        ),
        (
            "position",
            json!({ "look.position_x": 0.0, "look.position_y": 0.0 }),
            json!({ "look.position_x": 30.0, "look.position_y": 0.0 }),
            "position X 0px → 30px",
        ),
        (
            "opacity",
            json!({ "look.opacity": 100.0 }),
            json!({ "look.opacity": 100.0, "animation.opacity": { "keys": [] } }),
            "opacity animation added",
        ),
    ] {
        assert_eq!(told(knob_part(name), &style, was, now), expected);
    }
}

/// Лишних нулей нет, единица стоит там, где без неё число не прочесть, а плюс — только у поправки.
#[test]
fn units_read_the_way_they_are_spoken() {
    let effect = |effect: &'static str| {
        move |id: Id| {
            let mut effects = effect_catalog::built_in::effects().iter();
            let effect = effects.find(|own| own.id().as_str() == effect)?;
            effect.knobs().iter().find(|knob| knob.id() == id)
        }
    };
    let correction = effect("correction");
    let equalizer = effect("equalizer");
    let compressor = effect("compressor");
    type Knobs<'a> = &'a dyn Fn(Id) -> Option<&'static Knob>;
    let style: Knobs<'_> = &style;
    for (knobs, knob, was, now, expected) in [
        (style, "rotation", 0.0, 15.4, "rotation 0° → 15.4°"),
        (style, "rotation", 15.0, -90.0, "rotation 15° → −90°"),
        (&correction, "exposure", 0.0, 1.5, "exposure 0 → +1.5"),
        (&correction, "contrast", 20.0, -10.0, "contrast +20% → −10%"),
        (&correction, "contrast", 20.0, 0.0, "contrast +20% → 0%"),
        (&equalizer, "low", 0.0, 3.5, "low 0.0 → +3.5 dB"),
        (&compressor, "ratio", 2.0, 4.5, "ratio 2:1 → 4.5:1"),
    ] {
        let said = told(knob_part(knob), knobs, json!(was), json!(now));
        assert_eq!(said, expected);
    }
}

#[test]
fn a_keyframe_is_told_with_its_moment() {
    let opacity = Id::new("opacity").unwrap();
    let part = Part::Key("", opacity, Time::try_from_secs_f64(2.0).unwrap());
    let key = |value: f64| json!({ "at": "2s", "value": value });
    for (was, now, expected) in [
        (key(40.0), key(50.0), "at 2 s: opacity 40% → 50%"),
        (Value::Null, key(50.0), "opacity keyframe at 2 s added"),
        (key(40.0), Value::Null, "opacity keyframe at 2 s removed"),
    ] {
        assert_eq!(told(part, &style, was, now), expected);
    }
}

#[test]
fn an_object_is_added_removed_or_changed() {
    let whole = || json!({ "name": "Film" });
    let told = |was, now| told(Part::Whole, &style, was, now);
    assert_eq!(told(Value::Null, whole()), "added");
    assert_eq!(told(whole(), Value::Null), "removed");
    assert_eq!(told(whole(), json!({ "name": "Other" })), "changed");
}

#[test]
fn parts_without_a_knob_have_words_of_their_own() {
    let fades = |inn: &str, out: &str| json!({ "fade_in": inn, "fade_out": out });
    let letters = |text: &str| json!({ "content.text.text": text });
    let size = |width, height| json!({ "width": width, "height": height });
    for (name, was, now, expected) in [
        ("name", json!("A"), json!("B"), "renamed"),
        ("enabled", json!(true), json!(false), "switched off"),
        ("visible", json!(false), json!(true), "shown"),
        ("muted", json!(false), json!(true), "muted"),
        ("link", Value::Null, json!("link_group:4"), "linked"),
        ("at", json!("1s"), json!("0.6s"), "0.4 s earlier"),
        (
            "fades",
            fades("0s", "1s"),
            fades("0.5s", "1s"),
            "fade in 0 → 0.5 s",
        ),
        (
            "mix.volume",
            json!(-6.0),
            json!(-9.0),
            "volume −6.0 → −9.0 dB",
        ),
        (
            "mix.balance",
            json!(0.0),
            json!(-50.0),
            "balance center → 50% left",
        ),
        ("tempo", json!(120.0), json!(96.0), "tempo 120 → 96 BPM"),
        (
            "meter",
            json!({ "beats": 4, "unit": 4 }),
            json!({ "beats": 3, "unit": 4 }),
            "meter 4/4 → 3/4",
        ),
        (
            "frame_rate",
            json!("30"),
            json!("30000/1001"),
            "frame rate 30 → 29.97 fps",
        ),
        (
            "frame_size",
            size(1920, 1080),
            size(1080, 1920),
            "frame size 1920×1080 → 1080×1920",
        ),
        (
            "blend",
            json!("normal"),
            json!("color_burn"),
            "blend mode Normal → Color burn",
        ),
        (
            "motions",
            Value::Null,
            json!([{ "motion": "motion:1" }]),
            "motion added",
        ),
        (
            "copies",
            json!({ "values": {} }),
            Value::Null,
            "copies removed",
        ),
        (
            "text.letters",
            letters("Hi"),
            letters("Hello\nthere"),
            "“Hi” → “Hello there”",
        ),
        // Правило ядра новее окна: имени поля человек не видит.
        ("something_new", json!(1), json!(2), "changed"),
    ] {
        assert_eq!(told(Part::Named(name), &style, was, now), expected);
    }
}

#[test]
fn a_title_tells_only_what_its_part_is_about() {
    let look = |fill: &str, size: f64, weight: u32| {
        json!({ "content.text.design.style": {
            "fill": fill, "font": { "family": "Inter", "weight": weight },
            "colors": { "outline": "#000000" }, "values": { "size": size, "outline_width": 0.0 },
        }})
    };
    let (was, now) = (look("#ffffff", 72.0, 400), look("#ffcc00", 90.0, 700));
    for (name, expected) in [
        ("text.size", "text size 72px → 90px"),
        ("text.fill", "text color #ffffff → #ffcc00"),
        ("text.font", "font changed"),
        ("text.outline", "outline changed"),
    ] {
        let said = told(Part::Named(name), &text, was.clone(), now.clone());
        assert_eq!(said, expected);
    }
}

#[test]
fn an_effect_names_the_knobs_that_moved() {
    let settings = |radius: f64, mix: f64| {
        json!({
            "kind": { "named": { "name": "gaussian_blur", "print": "a" } },
            "values": { "radius": radius, "mix": mix },
        })
    };
    let part = Part::Named("settings");
    let said = told(part, &blur, settings(40.0, 100.0), settings(25.0, 100.0));
    assert_eq!(said, "radius 40px → 25px");
}

#[test]
fn a_dispute_tells_all_three_sides() {
    let subject = |part| Subject {
        part,
        knobs: &style,
    };
    let opacity = |value: f64| json!({ "look.opacity": value });
    let (base, ours, theirs) = (opacity(100.0), opacity(40.0), opacity(70.0));
    let told = |part, base: &Value, ours: Option<&Value>, theirs: Option<&Value>| {
        let told = dispute(subject(part), Some(base), [ours, theirs], Clash::SameThing);
        [told.was, told.mine, told.theirs]
    };
    let told_opacity = told(knob_part("opacity"), &base, Some(&ours), Some(&theirs));
    assert_eq!(
        told_opacity,
        ["Opacity was 100% in the common version", "40%", "70%"]
    );

    let place = |x: f64, y: f64| json!({ "look.position_x": x, "look.position_y": y });
    let sides = [place(0.0, 0.0), place(10.0, 0.0), place(0.0, -5.0)];
    let told_place = told(
        knob_part("position"),
        &sides[0],
        Some(&sides[1]),
        Some(&sides[2]),
    );
    let expected = [
        "Position X was 0px, position Y was 0px in the common version",
        "position X 10px, position Y 0px",
        "position X 0px, position Y −5px",
    ];
    assert_eq!(told_place, expected);

    let stood = standing("4s", "8.5s");
    let sides = [standing("3.6s", "8.1s"), standing("5s", "9.5s")];
    let told_shift = told(PLACE, &stood, Some(&sides[0]), Some(&sides[1]));
    let expected = [
        "It stood at 0:04 – 0:08.5 in the common version",
        "0.4 s earlier",
        "1 s later",
    ];
    assert_eq!(told_shift, expected);

    let there = json!({ "name": "Film" });
    let told_gone = told(Part::Whole, &there, None, Some(&json!({ "name": "Other" })));
    assert_eq!(
        told_gone,
        ["It was there in the common version", "removed", "changed"]
    );
}

/// Кривую в кнопку не уложить, а о правиле сказать нужно иначе: порознь обе перемены годны.
#[test]
fn a_dispute_without_short_values_says_so() {
    let moving = |key: f64| json!({ "look.opacity": key, "animation.opacity": { "keys": [key] } });
    let sides = [moving(1.0), moving(2.0), moving(3.0)];
    let subject = Subject {
        part: knob_part("opacity"),
        knobs: &style,
    };
    let pair = [Some(&sides[1]), Some(&sides[2])];
    let told = dispute(subject, Some(&sides[0]), pair, Clash::SameThing);
    assert_eq!(
        (told.was.as_str(), told.mine.as_str()),
        ("Opacity changed in both", "")
    );
    let told = dispute(subject, Some(&sides[0]), pair, Clash::DoNotFit);
    assert!(told.was.contains("do not fit together"), "{}", told.was);
}

/// Новая независимая часть документа приходит сюда вместе со своим словом.
#[test]
fn every_named_part_of_the_document_has_a_word() {
    for object in [
        DocumentObject::Project,
        DocumentObject::Clip(ClipId::from_value(1)),
        DocumentObject::Effect(EffectId::from_value(1)),
        DocumentObject::Track(TrackId::from_value(1)),
        DocumentObject::Marker(MarkerId::from_value(1)),
        DocumentObject::Media(MediaId::from_value(1)),
        DocumentObject::Compound(CompoundId::from_value(1)),
        DocumentObject::Instrument(InstrumentId::from_value(1)),
        DocumentObject::Pattern(PatternId::from_value(1)),
    ] {
        for part in named_parts(object) {
            assert!(noun(part).is_some(), "{object:?}: {part}");
        }
    }
}
