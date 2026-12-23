use super::*;
use crate::{Interpolation, Knob, KnobKind, KnobValue, Precision, Unit};

const FLARE: &str = r##"
format_version = 1
id = "anamorphic-flare"
name = "Anamorphic flare"
about = "Stretches bright highlights into horizontal streaks"
category = "Light"
tags = ["lens", "cinematic"]
author = "Fasticut"

[[knob]]
id = "shape"
name = "Aperture"
about = "Shape of the glow around highlights"
type = "enum"
default = "round"
options = [
    { id = "round", name = "Round" },
    { id = "blades", name = "Blades" },
]

[[knob]]
id = "blades"
name = "Blades"
about = "Number of aperture blades"
type = "integer"
default = 6
slider = [3, 12]
show_when = { shape = ["blades"] }

[[knob]]
id = "soften"
name = "Soften blades"
about = "Rounds the corners between the blades"
type = "boolean"
default = false
show_when = { shape = ["blades"] }

[[knob]]
id = "roundness"
name = "Roundness"
about = "The higher the value, the rounder the corners"
type = "float"
default = 0.5
slider = [0, 1]
show_when = { soften = [true] }

[[knob]]
id = "length"
name = "Length"
about = "The higher the value, the longer the streak"
group = "Streak"
type = "float"
unit = "percent"
default = 40
slider = [0, 100]
limits = [0, 500]

[[knob]]
id = "tint"
name = "Color"
about = "Color of the streak"
group = "Streak"
type = "color"
space = "light"
default = "#3366ff"

[[knob]]
id = "center"
name = "Center"
about = "Where the streaks point to"
type = "point"
default = [0.5, 0.5]

[[knob]]
id = "seed"
name = "Variation"
about = "Another random pattern of glints"
type = "seed"
"##;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn knob<'a>(effect: &'a Effect, name: &str) -> &'a Knob {
    effect.knob(id(name)).unwrap()
}

/// Описание с одной ручкой, у которой заданы ещё и `lines`.
fn with_knob(lines: &str) -> Result<Effect, DescriptionError> {
    Effect::from_toml(&format!(
        "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
         category = \"Test\"\n\
         [[knob]]\nid = \"switch\"\nname = \"Switch\"\nabout = \"Test\"\ntype = \"boolean\"\n\
         default = true\n\
         [[knob]]\nid = \"tested\"\nname = \"Tested\"\nabout = \"Test\"\n{lines}\n"
    ))
}

fn refusal(lines: &str) -> Problem {
    with_knob(lines).unwrap_err().problem().clone()
}

#[test]
fn a_whole_effect_is_read_from_one_description() {
    let flare = Effect::from_toml(FLARE).unwrap();
    assert_eq!(flare.id(), id("anamorphic-flare"));
    assert_eq!(
        (flare.name(), flare.category()),
        ("Anamorphic flare", "Light")
    );
    assert_eq!((flare.author(), flare.version()), (Some("Fasticut"), None));
    assert_eq!(flare.knobs().len(), 8);

    let length = knob(&flare, "length");
    assert_eq!(length.group(), Some("Streak"));
    assert_eq!(length.interpolation(), Interpolation::Smooth);
    let KnobKind::Number(number) = length.kind() else {
        panic!("длина — число");
    };
    assert_eq!((number.slider().most, number.limits().most), (100.0, 500.0));
    assert_eq!((number.unit(), number.step()), (Unit::Percent, 1.0));

    let KnobKind::Number(roundness) = knob(&flare, "roundness").kind() else {
        panic!("скругление — число");
    };
    // Без `limits` предел тот же, что у ползунка, а шаг соразмерен размаху.
    assert_eq!(
        (roundness.limits(), roundness.step()),
        (roundness.slider(), 0.01)
    );

    assert_eq!(
        knob(&flare, "center").default(),
        KnobValue::Vector2([0.5; 2])
    );
    assert_eq!(
        knob(&flare, "tint").default(),
        KnobValue::Color([0.2, 0.4, 1.0, 1.0])
    );
    let seed = knob(&flare, "seed");
    assert!(matches!(seed.kind(), KnobKind::Number(seed) if seed.precision() == Precision::Seed));
    assert_eq!(seed.interpolation(), Interpolation::Step);
}

/// Ручка видна, только когда видно и то, от чего она зависит.
#[test]
fn a_dependent_knob_appears_together_with_its_master() {
    let flare = Effect::from_toml(FLARE).unwrap();
    let shown = |shape: &str, soften: bool| -> Vec<&str> {
        let value_of = |knob: &Knob| match knob.id().as_str() {
            "shape" => KnobValue::Choice(id(shape)),
            "soften" => KnobValue::Flag(soften),
            _ => knob.default(),
        };
        let knobs = flare.knobs().iter().take(4);
        knobs
            .filter(|knob| flare.is_shown(knob, &value_of))
            .map(|knob| knob.id().as_str())
            .collect()
    };
    // Смягчение осталось включённым с прошлого раза, но без лепестков оно ни на что не влияет.
    assert_eq!(shown("round", true), ["shape"]);
    assert_eq!(shown("blades", false), ["shape", "blades", "soften"]);
    assert_eq!(
        shown("blades", true),
        ["shape", "blades", "soften", "roundness"]
    );
}

#[test]
fn a_knob_accepts_only_its_own_values() {
    let flare = Effect::from_toml(FLARE).unwrap();
    let accepted = |name: &str, value: KnobValue| knob(&flare, name).accepted(&value);
    assert_eq!(accepted("length", 900.0.into()), Some(500.0.into()));
    assert_eq!(accepted("blades", 6.6.into()), Some(7.0.into()));
    assert_eq!(accepted("length", f32::NAN.into()), None);
    assert_eq!(accepted("length", KnobValue::Flag(true)), None);
    assert_eq!(accepted("shape", KnobValue::Choice(id("star"))), None);
    assert_eq!(accepted("center", KnobValue::Vector3([0.0; 3])), None);
    assert_eq!(
        accepted("center", KnobValue::Vector2([-9.0, 0.3])),
        Some(KnobValue::Vector2([-1.0, 0.3]))
    );
    // Цвет ярче белого остаётся, непрозрачность у сплошного цвета полная.
    assert_eq!(
        accepted("tint", KnobValue::Color([4.0, -1.0, 0.5, 0.2])),
        Some(KnobValue::Color([4.0, 0.0, 0.5, 1.0]))
    );
}

#[test]
fn a_mistake_is_named_with_its_place() {
    let typo = FLARE.replace("slider = [3, 12]", "sliders = [3, 12]");
    let error = Effect::from_toml(&typo).unwrap_err();
    assert!(matches!(error.problem(), Problem::Syntax(text) if text.contains("sliders")));
    assert!(error.line().is_some(), "{error}");

    let outside = FLARE.replace("default = 6", "default = 60");
    let error = Effect::from_toml(&outside).unwrap_err();
    let header = FLARE.lines().position(|line| line == "id = \"blades\"");
    // Место ручки — строка её заголовка `[[knob]]`, она стоит прямо над именем.
    assert_eq!(error.line(), header);
    assert_eq!(
        error.to_string(),
        format!(
            "effect.toml, line {}, knob `blades`: `default` must lie inside `slider`",
            header.unwrap()
        )
    );

    let newer = FLARE.replace("format_version = 1", "format_version = 2");
    let error = Effect::from_toml(&newer).unwrap_err();
    assert_eq!(error.problem(), &Problem::OtherFormat { found: 2 });
    let nameless = FLARE.replace("name = \"Anamorphic flare\"", "name = \" \"");
    assert_eq!(
        Effect::from_toml(&nameless).unwrap_err().to_string(),
        "effect.toml, `name`: must not be empty"
    );
}

#[test]
fn contradictory_knobs_are_refused() {
    let float = "type = \"float\"\ndefault = 1\nslider = [0, 2]\n";
    assert!(with_knob(float).is_ok());
    let cases = [
        ("type = \"slider\"", Problem::UnknownType("slider".into())),
        ("type = \"curve\"", Problem::PlannedType("curve".into())),
        (
            "type = \"float\"\ndefault = 1",
            Problem::Missing { field: "slider" },
        ),
        (
            "type = \"boolean\"\ndefault = true\nslider = [0, 1]",
            Problem::Excess { field: "slider" },
        ),
        (
            "type = \"float\"\ndefault = 1\nslider = [0, 2]\nlimits = [1, 5]",
            Problem::SliderOutsideLimits,
        ),
        (
            "type = \"vector2\"\ndefault = [0, 9]\nlimits = [0, 1]",
            Problem::DefaultOutsideLimits,
        ),
        (
            "type = \"boolean\"\ndefault = true\nanimate = \"smooth\"",
            Problem::CannotBeSmooth,
        ),
        (
            "type = \"enum\"\ndefault = \"c\"\n\
             options = [{ id = \"a\", name = \"A\" }, { id = \"b\", name = \"B\" }]",
            Problem::DefaultNotAnOption,
        ),
        (
            "type = \"boolean\"\ndefault = true\nshow_when = { tested = [true] }",
            Problem::ConditionNotAbove("tested".into()),
        ),
        (
            "type = \"boolean\"\ndefault = true\nshow_when = { switch = [\"on\"] }",
            Problem::ConditionNeverHolds {
                knob: "switch".into(),
            },
        ),
    ];
    for (lines, problem) in cases {
        assert_eq!(refusal(lines), problem, "{lines}");
    }
    let expected = [
        "type = \"integer\"\ndefault = 1.5\nslider = [0, 2]",
        "type = \"float\"\ndefault = 1\nslider = [2, 0]",
        "type = \"float\"\ndefault = 1\nslider = [0, 2]\nstep = 0",
        "type = \"color\"\nspace = \"light\"\ndefault = \"#ffaa0080\"",
        "type = \"color\"\nspace = \"light\"\ndefault = \"#йй\"",
        "type = \"vector3\"\nlimits = [0, 1]\ndefault = [0, 0]",
    ];
    for lines in expected {
        assert!(
            matches!(refusal(lines), Problem::Expected { .. }),
            "{lines}"
        );
    }
}

#[test]
fn a_repeated_knob_is_refused() {
    let repeated = FLARE.replace("id = \"length\"", "id = \"blades\"");
    let error = Effect::from_toml(&repeated).unwrap_err();
    assert_eq!(error.problem(), &Problem::RepeatedId("blades".into()));
}
