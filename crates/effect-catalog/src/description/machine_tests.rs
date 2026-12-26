//! Память и шаги в описании: что понято и что отвергнуто словами, по которым автор исправит файл.
use super::*;
use crate::{Count, Effect, EffectFiles, MemoryShape, Settings, Stage};
use property::Id;
use std::sync::Arc;

const HEAD: &str = "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
                    category = \"Test\"\n";

fn amount(extra: &str) -> String {
    format!(
        "[[knob]]\nid = \"amount\"\nname = \"A\"\nabout = \"T\"\ntype = \"integer\"\ndefault = 40\n\
         slider = [1, 100]\nlimits = [0, 900]\n{extra}\n"
    )
}

const DOTS: &str = "[[memory]]\nid = \"dots\"\nof = \"vec2f\"\ncount = 10\n";
const MOVES: &str = "[[step]]\nshader = \"a.wgsl\"\nover = \"dots\"\n";
const DRAWS: &str = "[[pass]]\nshader = \"a.wgsl\"\n";

fn read(top: &str, rest: &str) -> Result<Effect, DescriptionError> {
    let shaders = [("a.wgsl", "fn own() {}"), ("both.wgsl", "const BOTH = 1;")];
    Effect::from_files(EffectFiles::new(&format!("{HEAD}{top}\n{rest}"), shaders))
}

fn problem(top: &str, rest: &str) -> String {
    read(top, rest).unwrap_err().to_string()
}

#[test]
fn memory_and_steps_are_read_with_their_sizes() {
    let still = amount("animate = \"never\"");
    let rest = format!(
        "{still}[[memory]]\nid = \"dots\"\nof = \"Dot\"\ncount = {{ knob = \"amount\", most = 50 }}\n\
         [[memory]]\nid = \"field\"\nof = \"f32\"\nrows = 64\nturns = true\n\
         [[step]]\nshader = \"a.wgsl\"\nover = \"field\"\nrepeat = 3\nturn = [\"field\"]\nvalues = {{ way = [1, 0] }}\n\
         [[pass]]\nid = \"shown\"\nstage = \"quads\"\nover = \"dots\"\nshader = \"a.wgsl\"\n{DRAWS}"
    );
    let effect = Arc::new(read("shared = \"both.wgsl\"\nsteps_per_second = 120", &rest).unwrap());
    let machine = effect.machine().unwrap();
    assert_eq!(machine.steps_per_second(), 120);
    let id = |name| Id::new(name).unwrap();
    assert_eq!(machine.place_of(id("field")), Some(1));
    assert_eq!(
        machine.memories()[1].shape(),
        MemoryShape::Grid(Count::Fixed(64))
    );
    assert_eq!(machine.steps()[0].turns(), [id("field")]);
    // Общий файл видят все шейдеры, а номера строк автора от него не сдвигаются.
    assert_eq!(
        machine.steps()[0].shader().text(),
        "fn own() {}\nconst BOTH = 1;"
    );
    assert_eq!(
        effect.passes()[0].stage(),
        Stage::Quads { over: id("dots") }
    );

    let MemoryShape::List(count) = machine.memories()[0].shape() else {
        panic!("точки лежат списком");
    };
    let settings = Settings::new(Arc::clone(&effect));
    let with = |value: f32| settings.with_value(id("amount"), &value.into()).unwrap();
    assert_eq!(settings.count(count), 40);
    assert_eq!(
        with(900.0).count(count),
        50,
        "больше обещанного памяти не дать"
    );
    assert_eq!(with(0.0).count(count), 1, "пустой памяти не бывает");
}

#[test]
fn a_broken_calculation_is_explained() {
    let own = format!("{DOTS}{MOVES}{DRAWS}");
    assert!(read("", &own).is_ok());
    for (top, rest, expected) in [
        ("", format!("{DOTS}{DRAWS}"), "go together"),
        ("", format!("{MOVES}{DRAWS}"), "go together"),
        ("warm_up = \"amount\"", DRAWS.to_owned(), "warm_up"),
        ("steps_per_second = 1000", own.clone(), "from 1 to 240"),
        ("applies_to = \"cut\"", own.clone(), "has no past"),
        (
            "shared = \"none.wgsl\"",
            own.clone(),
            "no shader file `none.wgsl`",
        ),
        (
            "",
            own.replace("over = \"dots\"", "over = \"dust\""),
            "called `dust`",
        ),
        (
            "",
            own.replace("over = \"dots\"", "over = \"dots\"\nturn = [\"dots\"]"),
            "turns = true",
        ),
        (
            "",
            own.replace("count = 10", "count = 0"),
            "from 1 to 1000000",
        ),
        (
            "",
            own.replace("count = 10", "count = 5\nrows = 9"),
            "either `count`",
        ),
        ("", own.replace("vec2f", "vec2f; }"), "a WGSL type"),
        (
            "",
            own.replace("count = 10", "count = { knob = \"amount\", most = 9 }"),
            "no knob `amount`",
        ),
        (
            "",
            format!(
                "{}{}",
                amount(""),
                own.replace("count = 10", "count = { knob = \"amount\", most = 9 }")
            ),
            "animate = \"never\"",
        ),
        ("", format!("{DOTS}{DOTS}{MOVES}{DRAWS}"), "dots"),
        (
            "",
            own.replace("[[pass]]", "[[pass]]\nstage = \"quads\"\nover = \"dots\""),
            "needs an `id`",
        ),
        (
            "",
            own.replace("[[pass]]", "[[pass]]\nstage = \"compute\""),
            "\"draw\" or \"quads\"",
        ),
    ] {
        let found = problem(top, &rest);
        assert!(found.contains(expected), "{expected}: {found}");
    }
    let line = read("", &own.replace("over = \"dots\"", "over = \"dust\""))
        .unwrap_err()
        .line();
    assert_eq!(line, Some(11), "место ошибки известно");
}
