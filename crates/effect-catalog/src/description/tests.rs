use super::*;
use crate::{Canvas, PassPicture, Role, Settings};
use property::{
    Curve, CurveAxis, CurveEnds, Grid, Id, Interpolation, Knob, KnobKind, KnobScope, KnobValue,
    Precision, Unit,
};
use std::sync::Arc;

const FLARE: &str = include_str!("../../samples/anamorphic-flare/effect.toml");

/// Описание вместе с шейдерами образца: сами тексты здесь не важны.
fn effect(description: &str) -> Result<Effect, DescriptionError> {
    let shaders = ["bright", "streak", "star", "compose"].map(|name| format!("{name}.wgsl"));
    let shaders = shaders.iter().map(|name| (name.as_str(), "fn pixel() {}"));
    Effect::from_files(EffectFiles::new(description, shaders))
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn knob<'a>(effect: &'a Effect, name: &str) -> &'a Knob {
    effect.knob(id(name)).unwrap()
}

/// Описание с одной ручкой, у которой заданы ещё и `lines`.
fn with_knob(lines: &str) -> Result<Effect, DescriptionError> {
    effect(&format!(
        "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
         category = \"Test\"\n\
         [[knob]]\nid = \"switch\"\nname = \"Switch\"\nabout = \"Test\"\ntype = \"boolean\"\n\
         default = true\n\
         [[knob]]\nid = \"tested\"\nname = \"Tested\"\nabout = \"Test\"\n{lines}\n\
         [[pass]]\nshader = \"bright.wgsl\"\n"
    ))
}

fn refusal(lines: &str) -> Problem {
    with_knob(lines).unwrap_err().problem().clone()
}

#[test]
fn a_whole_effect_is_read_from_one_description() {
    let flare = effect(FLARE).unwrap();
    assert_eq!(flare.id(), id("anamorphic-flare"));
    assert_eq!(
        (flare.name(), flare.category()),
        ("Anamorphic flare", "Light")
    );
    assert_eq!(
        (flare.author(), flare.version()),
        (Some("Fasticreator"), None)
    );
    // Девятая — общая для всех эффектов картинки.
    assert_eq!(flare.knobs().len(), 9);
    assert_eq!(knob(&flare, "mix").default(), 100.0.into());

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
    let flare = effect(FLARE).unwrap();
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
    let flare = effect(FLARE).unwrap();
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
    let error = effect(&typo).unwrap_err();
    assert!(
        matches!(error.problem(), Problem::Knob(KnobProblem::Syntax(text)) if text.contains("sliders"))
    );
    assert!(error.line().is_some(), "{error}");

    let outside = FLARE.replace("default = 6", "default = 60");
    let error = effect(&outside).unwrap_err();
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
    let error = effect(&newer).unwrap_err();
    assert_eq!(error.problem(), &Problem::OtherFormat { found: 2 });
    let nameless = FLARE.replace("name = \"Anamorphic flare\"", "name = \" \"");
    assert_eq!(
        effect(&nameless).unwrap_err().to_string(),
        "effect.toml, `name`: must not be empty"
    );
}

#[test]
fn contradictory_knobs_are_refused() {
    let float = "type = \"float\"\ndefault = 1\nslider = [0, 2]\n";
    assert!(with_knob(float).is_ok());
    let cases = [
        (
            "type = \"slider\"",
            KnobProblem::UnknownType("slider".into()),
        ),
        (
            "type = \"matrix\"",
            KnobProblem::PlannedType("matrix".into()),
        ),
        (
            "type = \"curve\"\ndefault = [[0, 0], [1, 2]]",
            KnobProblem::DefaultOutsideLimits,
        ),
        (
            "type = \"grid\"\nsize = [3, 3]\ndefault = 1",
            KnobProblem::Excess { field: "default" },
        ),
        (
            "type = \"float\"\ndefault = 1",
            KnobProblem::Missing { field: "slider" },
        ),
        (
            "type = \"boolean\"\ndefault = true\nslider = [0, 1]",
            KnobProblem::Excess { field: "slider" },
        ),
        (
            "type = \"float\"\ndefault = 1\nslider = [0, 2]\nlimits = [1, 5]",
            KnobProblem::SliderOutsideLimits,
        ),
        (
            "type = \"vector2\"\ndefault = [0, 9]\nlimits = [0, 1]",
            KnobProblem::DefaultOutsideLimits,
        ),
        (
            "type = \"boolean\"\ndefault = true\nanimate = \"smooth\"",
            KnobProblem::CannotBeSmooth,
        ),
        (
            "type = \"enum\"\ndefault = \"c\"\n\
             options = [{ id = \"a\", name = \"A\" }, { id = \"b\", name = \"B\" }]",
            KnobProblem::DefaultNotAnOption,
        ),
        (
            "type = \"boolean\"\ndefault = true\nshow_when = { tested = [true] }",
            KnobProblem::ConditionNotAbove("tested".into()),
        ),
        (
            "type = \"boolean\"\ndefault = true\nshow_when = { switch = [\"on\"] }",
            KnobProblem::ConditionNeverHolds {
                knob: "switch".into(),
            },
        ),
    ];
    for (lines, problem) in cases {
        assert_eq!(refusal(lines), Problem::Knob(problem), "{lines}");
    }
    let expected = [
        "type = \"integer\"\ndefault = 1.5\nslider = [0, 2]",
        "type = \"float\"\ndefault = 1\nslider = [2, 0]",
        "type = \"float\"\ndefault = 1\nslider = [0, 2]\nstep = 0",
        "type = \"color\"\nspace = \"light\"\ndefault = \"#ffaa0080\"",
        "type = \"color\"\nspace = \"light\"\ndefault = \"#йй\"",
        "type = \"vector3\"\nlimits = [0, 1]\ndefault = [0, 0]",
        "type = \"curve\"\ndefault = [[0, 0]]",
        "type = \"curve\"\ndefault = [[0.5, 0], [0.5, 1]]",
        "type = \"gradient\"\nspace = \"light\"\ndefault = [{ at = 0, color = \"#000000\" }]",
        "type = \"gradient\"\nspace = \"light\"\n\
         default = [{ at = 0, color = \"#00000080\" }, { at = 1, color = \"#ffffff\" }]",
        "type = \"curve\"\naxis = \"hue\"",
        "type = \"curve\"\naxis = \"hue\"\ndefault = [[0, 0], [1, 0]]",
        "type = \"curve\"\ncolor = \"red\"",
        "type = \"warper\"\nsize = [2, 3]",
        "type = \"grid\"\nsize = [3, 90]",
        "type = \"grid\"\nsize = [3, 3]\nlimits = [0.1, 1]",
    ];
    for lines in expected {
        assert!(
            matches!(refusal(lines), Problem::Knob(KnobProblem::Expected { .. })),
            "{lines}"
        );
    }
}

#[test]
fn curves_gradients_and_grids_are_read_and_keep_their_limits() {
    let read = |lines: &str| {
        with_knob(lines)
            .unwrap()
            .knob(id("tested"))
            .unwrap()
            .clone()
    };
    let curve = read("type = \"curve\"\nlimits = [-1, 1]");
    let KnobValue::Curve(line) = curve.default() else {
        panic!("кривая");
    };
    assert_eq!(line.points(), [[0.0, -1.0], [1.0, 1.0]]);
    assert_eq!(curve.interpolation(), Interpolation::Smooth);
    let high = KnobValue::Curve(Curve::new(vec![[0.0, 5.0], [0.5, 0.2]]).unwrap());
    let kept = KnobValue::Curve(Curve::new(vec![[0.0, 1.0], [0.5, 0.2]]).unwrap());
    assert_eq!(curve.accepted(&high), Some(kept));

    let gradient = read(
        "type = \"gradient\"\nspace = \"screen\"\n\
         default = [{ at = 0, color = \"#000000\" }, { at = 0.5, color = \"#ffffff\" }]",
    );
    let KnobValue::Gradient(colours) = gradient.default() else {
        panic!("градиент");
    };
    assert_eq!(colours.color_at(0.25), [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(gradient.accepted(&curve.default()), None);

    let grid = read("type = \"grid\"\nsize = [3, 2]\nlimits = [-0.5, 0.5]");
    let shifted = |size, shift| KnobValue::Grid(Grid::new(size, vec![shift; 6]).unwrap());
    let kept = Some(shifted([3, 2], [0.5, -0.1]));
    assert_eq!(grid.accepted(&shifted([3, 2], [2.0, -0.1])), kept);
    assert_eq!(
        grid.accepted(&shifted([2, 3], [0.0; 2])),
        None,
        "размер другой версии"
    );
}

#[test]
fn colour_tools_know_their_place_and_limits() {
    let read = |lines: &str| {
        with_knob(lines)
            .unwrap()
            .knob(id("tested"))
            .unwrap()
            .clone()
    };
    let around = read(
        "type = \"curve\"\naxis = \"hue\"\nlimits = [-1, 1]\ngraph = \"Hue\"\n\
         page = \"Hue\"\ncolor = \"#ff0000\"\ndefault = [[0, 0], [0.5, 0]]",
    );
    let KnobKind::Curve(kind) = around.kind() else {
        panic!("кривая");
    };
    assert_eq!((kind.axis(), kind.graph()), (CurveAxis::Hue, Some("Hue")));
    assert_eq!(kind.color(), Some([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(around.page(), Some("Hue"));
    // Обычная кривая на круг оттенков не ложится: у неё есть края.
    let points = vec![[0.0, 0.0], [0.5, 0.4]];
    let open = Curve::new(points.clone()).unwrap();
    let joined = Curve::with_ends(points, CurveEnds::Joined).unwrap();
    assert_eq!(around.accepted(&KnobValue::Curve(open)), None);
    let joined = KnobValue::Curve(joined);
    assert_eq!(around.accepted(&joined), Some(joined.clone()));

    let range = read("type = \"range\"\ndefault = 0.1\nlimits = [0.05, 0.2]");
    assert_eq!(range.default(), KnobValue::Vector4([0.1, 0.0, 0.0, 0.0]));
    assert_eq!(
        range.accepted(&KnobValue::Vector4([0.9, -5.0, 0.5, 2.0])),
        Some(KnobValue::Vector4([0.2, -1.0, 0.5, 1.0]))
    );
    let outside = "type = \"range\"\ndefault = 0.3\nlimits = [0.05, 0.2]";
    assert_eq!(
        refusal(outside),
        Problem::Knob(KnobProblem::DefaultOutsideLimits)
    );

    let warper = read("type = \"warper\"\nsize = [12, 3]");
    let far = Grid::new([12, 3], vec![[9.0, -0.5]; 36]).unwrap();
    let near = Grid::new([12, 3], vec![[2.0, -0.5]; 36]).unwrap();
    assert_eq!(
        warper.accepted(&KnobValue::Grid(far)),
        Some(KnobValue::Grid(near))
    );
}

#[test]
fn a_repeated_knob_is_refused() {
    let repeated = FLARE.replace("id = \"length\"", "id = \"blades\"");
    let error = effect(&repeated).unwrap_err();
    assert_eq!(
        error.problem(),
        &Problem::Knob(KnobProblem::RepeatedId("blades".into()))
    );
}

#[test]
fn passes_are_read_in_order() {
    let flare = Arc::new(effect(FLARE).unwrap());
    let [bright, streak, star, compose] = flare.passes() else {
        panic!("проходов четыре");
    };
    assert_eq!(bright.shader().label(), "anamorphic-flare/bright.wgsl");
    assert_eq!(bright.canvas(), Canvas::Share(0.25));
    assert_eq!(streak.value("samples"), Some(&24.0.into()));
    assert_eq!(streak.value("length"), None, "это ручка, а не постоянная");
    assert_eq!(compose.canvas(), Canvas::Share(1.0));
    assert_eq!(compose.pictures(), [PassPicture::Original]);
    // Вариант списка шейдер сравнивает с именем, а строки автора остаются на своих местах.
    let text = star.shader().text();
    assert_eq!(
        text,
        "const SHAPE_ROUND: f32 = 0.0; const SHAPE_BLADES: f32 = 1.0; fn pixel() {}"
    );

    let round = Settings::new(Arc::clone(&flare));
    assert!(round.runs(bright) && !round.runs(star));
    let blades = KnobValue::Choice(id("blades"));
    let blades = round.with_value(id("shape"), &blades).unwrap();
    assert!(blades.runs(star));
    let faint = round.with_value(id("mix"), &25.0.into()).unwrap();
    assert_eq!((round.mix(), faint.mix()), (1.0, 0.25));
}

#[test]
fn a_wrong_pass_is_named() {
    const HEAD: &str = "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
        category = \"Test\"\n[[knob]]\nid = \"blur-size\"\nname = \"Size\"\nabout = \"Test\"\n\
        type = \"float\"\nunit = \"pixels\"\ndefault = 1\nslider = [0, 9]\n\
        [[knob]]\nid = \"share\"\nname = \"Share\"\nabout = \"Test\"\n\
        type = \"float\"\ndefault = 1\nslider = [0, 9]\n";
    let read = |passes: &str| effect(&format!("{HEAD}{passes}"));
    let refusal = |passes: &str| read(passes).unwrap_err().problem().clone();
    let pass = |line: &str| format!("[[pass]]\nshader = \"bright.wgsl\"\n{line}\n");

    assert_eq!(refusal(""), Problem::NoPasses);
    assert_eq!(
        refusal("[[pass]]\nshader = \"lost.wgsl\""),
        Problem::NoShader("lost.wgsl".into())
    );
    assert!(read(&pass("canvas = { knob = \"blur-size\", most = 24 }")).is_ok());
    for canvas in [
        "canvas = 0",
        "canvas = 2",
        // Ручка не в пикселях, и такой ручки нет.
        "canvas = { knob = \"share\", most = 24 }",
        "canvas = { knob = \"lost\", most = 24 }",
        "canvas = { knob = \"blur-size\", most = 1 }",
    ] {
        let problem = refusal(&pass(canvas));
        assert!(
            matches!(problem, Problem::Knob(KnobProblem::Expected { .. })),
            "{canvas}"
        );
    }
    let taken = |name: &str| Problem::Knob(KnobProblem::RepeatedId(name.to_owned()));
    assert_eq!(
        refusal(&pass("values = { blur_size = 1 }")),
        taken("blur_size")
    );
    assert_eq!(
        refusal(&pass("values = { a-b = 1 }")),
        Problem::BadField("a-b".into())
    );
    assert_eq!(refusal(&pass("id = \"original\"")), taken("original"));
    let glow = pass("id = \"glow\"");
    assert_eq!(refusal(&format!("{glow}{glow}")), taken("glow"));
    let with = pass("with = [\"original\", \"glow\"]");
    assert!(read(&format!("{glow}{with}")).is_ok());
    assert_eq!(
        refusal(&format!("{with}{glow}")),
        Problem::PictureNotAbove {
            name: "glow".into(),
            known: "`original`",
        }
    );
    let sound = HEAD.replacen("category", "applies_to = \"sound\"\ncategory", 1);
    assert!(effect(&sound).is_ok(), "звук рисовать нечем и незачем");
    let error = effect(&format!("{sound}{glow}")).unwrap_err();
    assert_eq!(
        error.problem(),
        &Problem::Knob(KnobProblem::Excess { field: "pass" })
    );
}

#[test]
fn the_name_of_the_common_slider_is_taken() {
    let mine = FLARE.replace("id = \"length\"", "id = \"mix\"");
    let error = effect(&mine).unwrap_err();
    assert_eq!(
        error.problem(),
        &Problem::Knob(KnobProblem::ReservedId("mix".into()))
    );
}

#[test]
fn a_tile_shows_the_effect_at_its_best() {
    let blur = crate::built_in::gaussian_blur();
    let radius = id("radius");
    let shown = blur.tile_settings();
    assert_ne!(
        shown.value(radius),
        Some(&blur.knob(radius).unwrap().default())
    );

    let tile = |lines: &str| {
        let mut files = blur.files().clone();
        let (head, _) = files.description.split_once("[tile]").unwrap();
        files.description = format!("{head}{lines}");
        Effect::from_files(files)
    };
    let plain = tile("").unwrap();
    let factory = crate::Settings::new(std::sync::Arc::new(plain.clone()));
    assert_eq!(std::sync::Arc::new(plain).tile_settings(), factory);

    let problem = |lines: &str| tile(lines).unwrap_err().problem().clone();
    let unknown = problem("[tile]\nvalues = { radios = 1 }");
    assert_eq!(unknown, Problem::UnknownKnob("radios".to_owned()));
    // За пределами ручки: подправить молча значило бы скрыть ошибку.
    let outside = problem("[tile]\nvalues = { radius = 5000 }");
    assert!(matches!(
        outside,
        Problem::Knob(KnobProblem::Expected {
            field: "values",
            ..
        })
    ));
}

/// Описание перехода с одной ручкой `radius`, у которой заданы ещё и `knob`.
fn cut(knob: &str, pass: &str) -> Result<Effect, DescriptionError> {
    effect(&format!(
        "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
         category = \"Test\"\napplies_to = \"cut\"\n\
         [[knob]]\nid = \"radius\"\nname = \"Radius\"\nabout = \"Test\"\ntype = \"float\"\n\
         default = 10\nslider = [0, 20]\n{knob}\n\
         [[pass]]\nshader = \"bright.wgsl\"\n{pass}\n"
    ))
}

#[test]
fn a_transition_has_two_pictures_and_its_own_pace() {
    let both = cut(
        "course = \"peak\"",
        "over = \"incoming\"\nwith = [\"outgoing\"]",
    )
    .unwrap();
    assert_eq!(both.role(), Role::Cut);
    let pass = &both.passes()[0];
    assert_eq!(pass.over(), Some(PassPicture::Incoming));
    assert_eq!(pass.pictures(), [PassPicture::Original]);
    assert!(both.knob(id("mix")).is_none(), "смешивать переход не с чем");

    let settings = Settings::new(Arc::new(both));
    let radius = |progress| settings.on_the_way(progress).value(id("radius")).cloned();
    assert_eq!(radius(0.5), Some(10.0.into()));
    assert_eq!(
        radius(0.0),
        Some(0.0.into()),
        "на краях перехода размытия нет"
    );
    assert_eq!(settings.progress(0.25), 0.25, "заводской темп ровный");
    let slow = Curve::new(vec![[0.0, 0.0], [0.5, 0.1], [1.0, 1.0]]).unwrap();
    let slow = settings.with_value(id("pace"), &KnobValue::Curve(slow));
    assert_eq!(slow.unwrap().progress(0.5), 0.1);
}

#[test]
fn what_belongs_to_a_transition_is_refused_elsewhere() {
    let problem = |result: Result<Effect, DescriptionError>| result.unwrap_err().problem().clone();
    assert_eq!(
        refusal("type = \"float\"\ndefault = 1\nslider = [0, 2]\ncourse = \"peak\""),
        Problem::Knob(KnobProblem::CourseWithoutCut)
    );
    let foreign = |known, name: &str| Problem::PictureNotAbove {
        name: name.to_owned(),
        known,
    };
    assert_eq!(
        problem(cut("", "with = [\"original\"]")),
        foreign("`outgoing`, `incoming`", "original")
    );
    let limits = cut("course = \"peak\"\nlimits = [-5, 20]", "");
    assert!(limits.is_ok());
    let quads = problem(cut("", "id = \"a\"\nstage = \"quads\"\nover = \"dots\""));
    assert_eq!(quads, Problem::UnknownMemory("dots".to_owned()));
}

#[test]
fn wheels_and_zones_keep_their_shape() {
    let wheel = "type = \"wheel\"\nlimits = [-3, 3]\nscope = \"vectorscope\"";
    let effect = with_knob(wheel).unwrap();
    let wheel = knob(&effect, "tested");
    assert_eq!(wheel.default(), KnobValue::Vector3([0.0; 3]));
    assert_eq!(wheel.interpolation(), Interpolation::Smooth);
    assert_eq!(wheel.scope(), Some(KnobScope::Vectorscope));
    // За краем круга направление остаётся, яркость ограничивается сама по себе.
    let far = wheel.accepted(&KnobValue::Vector3([3.0, 4.0, -9.0]));
    assert_eq!(far, Some(KnobValue::Vector3([0.6, 0.8, -3.0])));
    assert_eq!(wheel.accepted(&KnobValue::Vector2([0.0; 2])), None);

    let zones = "type = \"tones\"\nlimits = [-6, 4]\ndefault = [-2, 1]";
    let effect = with_knob(zones).unwrap();
    let zones = knob(&effect, "tested");
    let crossed = zones.accepted(&KnobValue::Vector2([2.0, -9.0]));
    assert_eq!(crossed, Some(KnobValue::Vector2([2.0, 2.0])));

    let expected = |field, expected| KnobProblem::Expected { field, expected };
    for (lines, problem) in [
        (
            "type = \"wheel\"\nlimits = [1, 3]",
            expected("limits", "a range that includes 0"),
        ),
        (
            "type = \"wheel\"\nlimits = [-1, 1]\ndefault = [0, 0, 0]",
            KnobProblem::Excess { field: "default" },
        ),
        (
            "type = \"tones\"\nlimits = [-6, 4]\ndefault = [1, -2]",
            expected(
                "default",
                "two numbers: where shadows end and where highlights begin",
            ),
        ),
        (
            "type = \"tones\"\nlimits = [-1, 1]\ndefault = [-2, 1]",
            KnobProblem::DefaultOutsideLimits,
        ),
    ] {
        assert_eq!(refusal(lines), Problem::Knob(problem), "{lines}");
    }
}

#[test]
fn a_slider_may_show_where_it_leads() {
    let number = "type = \"float\"\ndefault = 0\nslider = [-1, 1]\ncolors = ";
    let effect = with_knob(&format!("{number}[\"#0000ff\", \"#ff0000\"]")).unwrap();
    let KnobKind::Number(slider) = knob(&effect, "tested").kind() else {
        panic!("это число");
    };
    let ends = [[0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]];
    assert_eq!(slider.colors(), Some(ends));
    let hint = "two colors like \"#ff8800\"";
    let problem = refusal(&format!("{number}[\"blue\", \"#ff0000\"]"));
    assert_eq!(
        problem,
        Problem::Knob(KnobProblem::Expected {
            field: "colors",
            expected: hint
        })
    );
}
