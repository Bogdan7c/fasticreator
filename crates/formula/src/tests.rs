use super::{wgsl::OtherMoments, *};
use std::collections::HashMap;

/// Студия теста: `Width` = 400, `place` = (30, 40), время 2 с; `Width` в другой момент — сам момент × 100.
struct Studio;

const REFERENCES: [Reference<'static>; 3] = [
    Reference {
        name: "Width",
        kind: Kind::Number,
    },
    Reference {
        name: "place",
        kind: Kind::Vector(2),
    },
    Reference {
        name: "is_on",
        kind: Kind::Flag,
    },
];

impl Surroundings for Studio {
    fn input(&self, input: Input) -> f32 {
        match input {
            Input::Own { part } => 10.0 + part as f32,
            Input::Time => 2.0,
            Input::Seed => 5.0,
            Input::Index => 7.0,
            Input::Count => 12.0,
            Input::Reference { number: 0, .. } => 400.0,
            Input::Reference { number: 1, part } => [30.0, 40.0][part],
            Input::Reference { .. } => 1.0,
        }
    }

    fn read(&self, number: usize, _: usize, seconds: f32) -> f32 {
        assert_eq!(number, 0);
        seconds * 100.0
    }
}

fn words(own: Kind) -> Words<'static> {
    Words {
        own,
        references: &REFERENCES,
        repeats: Repeats::Once,
    }
}

fn formula(text: &str, own: Kind) -> Formula {
    Formula::new(text, &words(own), Version::CURRENT)
        .unwrap_or_else(|mistake| panic!("{text}: {mistake} ({:?})", mistake.at))
}

fn number(text: &str) -> f32 {
    formula(text, Kind::Number).now(&Studio).parts()[0]
}

fn mistake(text: &str) -> (String, String) {
    let refused = Formula::new(text, &words(Kind::Number), Version::CURRENT);
    let mistake = refused.expect_err(text);
    (text[mistake.at.clone()].to_owned(), mistake.text)
}

#[test]
fn formulas_mean_what_they_say() {
    for (text, expected) in [
        ("Width * 0.5 + 20", 220.0),
        ("1 + 2 * 3 - 4 / 2", 5.0),
        ("(1 + 2) * 3", 9.0),
        ("-Width / -(2)", 200.0),
        ("--3", 3.0),
        (".5 + 1.", 1.5),
        ("value + time", 12.0),
        ("7 % 3", 1.0),
        ("-1 % 3", 2.0),
        ("place.x + place.y", 70.0),
        ("(place * 2 + 1).y", 81.0),
        ("length(place)", 50.0),
        ("Width.at(time - 0.5)", 150.0),
        ("if time > 1 { 5 } else { 6 }", 5.0),
        ("if time > 3 { 5 } else if is_on { 7 } else { 6 }", 7.0),
        ("if !(time >= 2 && 1 < 0) || false { 1 } else { 2 }", 1.0),
        (
            "if time == 2 && time != 3 && time <= 2 { 1 } else { 0 }",
            1.0,
        ),
        ("let half = Width / 2; let more = half + 1; more * 2", 402.0),
        ("let x = 1; { let x = 2; x } + x", 3.0),
        ("clamp(Width, 0, 100) + min(3, 4) + max(3, 4)", 107.0),
        ("mix(10, 20, 0.25)", 12.5),
        ("smoothstep(0, 4, time)", 0.5),
        ("round(2.5) + floor(-0.5) + ceil(0.2) + sign(-9)", 2.0),
        ("fract(3.25)", 0.25),
        ("sqrt(81) + pow(2, 10) + pow(-2, 3) + pow(2, -1)", 1025.5),
        ("degrees(pi)", 180.0),
        ("mix(place, vec2(0, 0), 0.5).x;", 15.0),
    ] {
        assert_eq!(number(text), expected, "{text}");
    }
    for (text, expected) in [
        ("sin(pi / 6)", 0.5),
        ("cos(0)", 1.0),
        ("tan(pi / 4)", 1.0),
        ("degrees(atan2(1, -1))", 135.0),
        ("degrees(atan2(-1, 0))", -90.0),
        ("exp(1)", std::f32::consts::E),
        ("ln(exp(3))", 3.0),
        ("pow(2, 0.5)", std::f32::consts::SQRT_2),
    ] {
        assert!(
            (number(text) - expected).abs() < 2e-3,
            "{text}: {}",
            number(text)
        );
    }
}

#[test]
fn vectors_and_flags_fit_their_knobs() {
    let answer = formula("value + vec2(1, time)", Kind::Vector(2)).now(&Studio);
    assert_eq!(answer.parts(), [11.0, 13.0]);
    let answer = formula("time > 1", Kind::Flag).now(&Studio);
    assert_eq!(answer.parts(), [1.0]);
    let answer = formula("vec4(1, 0.5, 0, 1) * 0.5", Kind::Vector(4)).now(&Studio);
    assert_eq!(answer.parts(), [0.5, 0.25, 0.0, 0.5]);
    // Дрожание у места по ширине и по высоте разное.
    let answer = formula("shake(3, 10)", Kind::Vector(2)).now(&Studio);
    assert_ne!(answer.parts()[0], answer.parts()[1]);
}

#[test]
fn a_mistake_shows_its_place_and_says_what_to_do() {
    for (text, place, says) in [
        ("Widht * 2", "Widht", "Did you mean “Width”?"),
        ("clmap(1, 2, 3)", "clmap(1, 2, 3)", "Did you mean “clamp”?"),
        ("clamp(1, 2)", "clamp(1, 2)", "clamp(x, low, high)"),
        ("sin", "sin", "with brackets: sin(angle)"),
        ("Width *", "", "a value is missing"),
        ("Width 2", "2", "a sign is missing"),
        ("(1 + 2", "", "“)” is expected"),
        ("1 + (2, 3)", ",", "a dot in 1.5"),
        (
            "place",
            "place",
            "needs one number, but the formula gives two numbers",
        ),
        (
            "place + vec3(1, 2, 3)",
            "place + vec3(1, 2, 3)",
            "do not go together",
        ),
        ("place.z", "place.z", "Two numbers have no part “z”"),
        ("if time { 1 } else { 2 }", "time", "Yes or no is needed"),
        ("if time > 1 { 1 }", "", "needs “else”"),
        ("1 < time < 3", "3", "&&"),
        ("(time > 1) + 1", "(time > 1)", "Use “if”"),
        ("time.at(1)", "time", "Only a linked knob"),
        ("Width.sin()", "sin", "sin(…)"),
        ("Width # 2", "#", "does not belong"),
        ("1.2.3", "1.2.3", "is not a number"),
        ("Ширина * 2", "Ширина", "Nothing is called “Ширина”"),
        ("", "", "a value is missing"),
    ] {
        let (at, text_of) = mistake(text);
        assert_eq!(at, place, "{text}: {text_of}");
        assert!(text_of.contains(says), "{text}: {text_of}");
    }
}

/// Место ошибки всегда можно подчеркнуть, каким бы ни был текст: оно не режет букву пополам.
#[test]
fn any_text_is_either_a_formula_or_a_mistake_inside_it() {
    let pieces = [
        "Width", "place", ".x", ".at(", "(", ")", "{", "}", "if ", "else", "let a = ", ";", ",",
        "1", ".5", "1e9", "+", "-", "*", "/", "%", "<", "==", "&&", "!", "sin(", "vec2(", "shake(",
        "ї", "“", "\n", " ", "time", "\0",
    ];
    let mut dice = Dice(7);
    for _ in 0..20_000 {
        let count = dice.below(12);
        let text: String = (0..count)
            .map(|_| pieces[dice.below(pieces.len())])
            .collect();
        match Formula::new(&text, &words(Kind::Number), Version::CURRENT) {
            Ok(formula) => assert!(formula.now(&Studio).parts()[0].is_finite(), "{text}"),
            Err(mistake) => assert!(
                text.get(mistake.at.clone()).is_some(),
                "{text:?}: {mistake:?}"
            ),
        }
    }
}

#[test]
fn a_hostile_formula_is_refused_quickly() {
    let nested = format!("{}1{}", "(".repeat(5_000), ")".repeat(5_000));
    let chain = format!("{}{{ 1 }}", "if time > 1 { 1 } else ".repeat(400));
    let minuses = format!("{}1", "-".repeat(9_000));
    let long = "1 + ".repeat(5_000) + "1";
    // Каждое имя вдвое длиннее прежнего: раскрытое целиком, это было бы 2^300 сложений.
    let doubling: String = (1..300)
        .map(|step| format!("let a{step} = a{} + a{}*time;", step - 1, step - 1))
        .collect();
    let doubling = format!("let a0 = time; {doubling} a299");
    let noises: Vec<String> = (0..600).map(|n| format!("noise(time*{n}.5)")).collect();
    let noises = noises.join("+");
    let started = std::time::Instant::now();
    for text in [nested, chain, long, noises] {
        assert!(Formula::new(&text, &words(Kind::Number), Version::CURRENT).is_err());
    }
    // Одинаковое считается один раз, поэтому удвоения безвредны.
    assert!(formula(&doubling, Kind::Number).graph.ops.len() < 1_000);
    let _signs_do_not_nest = Formula::new(&minuses, &words(Kind::Number), Version::CURRENT);
    assert!(started.elapsed().as_secs() < 2);
}

/// Числа, на которых ломается обычный счёт.
pub(crate) const HARD: [f32; 22] = [
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    -0.5,
    2.0,
    1e-3,
    1e-30,
    1e-45,
    -1e-45,
    std::f32::consts::PI,
    100.25,
    -1000.75,
    4_194_303.5,
    4_194_304.0,
    16_777_217.0,
    1e20,
    -1e30,
    f32::MAX,
    f32::MIN,
    f32::MIN_POSITIVE,
];

struct Pair(f32, f32);

impl Surroundings for Pair {
    fn input(&self, input: Input) -> f32 {
        match input {
            Input::Own { .. } => self.0,
            _ => self.1,
        }
    }

    fn read(&self, _: usize, _: usize, seconds: f32) -> f32 {
        seconds
    }
}

#[test]
fn every_function_answers_any_number() {
    let texts = [
        "value + time",
        "value - time",
        "value * time",
        "value / time",
        "value % time",
        "sin(value)",
        "tan(value)",
        "exp(value)",
        "ln(value)",
        "sqrt(value)",
        "atan2(value, time)",
        "pow(value, time)",
        "pow(value, -3)",
        "rand(value + time)",
        "noise(value * time)",
        "round(value) + ceil(time)",
        "smoothstep(value, time, 1)",
        "clamp(value, time, 1)",
        "mix(value, time, value)",
        "value.x",
        "1 / (value - value)",
    ];
    let outside = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    for text in texts.iter().filter(|text| **text != "value.x") {
        let formula = formula(text, Kind::Number);
        for one in HARD.into_iter().chain(outside) {
            for other in HARD.into_iter().chain(outside) {
                let answer = formula.now(&Pair(one, other)).parts()[0];
                assert!(
                    answer.is_finite(),
                    "{text} при {one:e} и {other:e}: {answer}"
                );
            }
        }
    }
    let at = |text: &str, value: f32| formula(text, Kind::Number).now(&Pair(value, 0.0)).parts()[0];
    for (text, value, expected) in [
        ("value / time", 5.0, 0.0),
        ("value % time", 5.0, 5.0),
        ("sqrt(value)", -4.0, 0.0),
        ("ln(value)", 0.0, 0.0),
        ("ln(value)", -1.0, 0.0),
        ("pow(value, 0.5)", -4.0, 0.0),
        ("pow(value, 0.5)", 0.0, 0.0),
        ("pow(value, 0)", 0.0, 1.0),
        ("atan2(value, time)", 0.0, 0.0),
        ("value * value", 1e30, 0.0),
        ("floor(value)", 16_777_217.0, 16_777_217.0),
        ("value + 1", f32::NAN, 1.0),
    ] {
        assert_eq!(at(text, value), expected, "{text} при {value}");
    }
}

#[test]
fn own_functions_are_close_to_the_true_ones() {
    let worst =
        |own: fn(f32) -> f32, true_one: fn(f64) -> f64, from: f32, to: f32, is_share: bool| {
            (0..=200_000).fold(0.0f64, |worst, step| {
                let place = from + (to - from) * step as f32 / 200_000.0;
                let expected = true_one(f64::from(place));
                let miss = (f64::from(own(place)) - expected).abs();
                worst.max(if is_share {
                    miss / expected.abs().max(1e-30)
                } else {
                    miss
                })
            })
        };
    assert!(worst(numbers::sin, f64::sin, -30.0, 30.0, false) < 5e-6);
    // Дальше неточен уже сам угол: у `f32` на тысяче шаг — шесть стотысячных.
    assert!(worst(numbers::sin, f64::sin, -1000.0, 1000.0, false) < 1e-4);
    assert!(worst(numbers::exp, f64::exp, -80.0, 80.0, true) < 5e-6);
    assert!(worst(numbers::ln, f64::ln, 1e-3, 1000.0, false) < 1e-6);
    let angle = |place: f32| numbers::atan2(place.sin(), place.cos());
    assert!(worst(angle, |place| place, -3.1, 3.1, false) < 1e-4);
    // Как бы ни был велик угол, волна из своих берегов не выходит.
    let huge = (0..200_000).map(|step| 1.000_2f32.powi(step - 100_000) * 1e3);
    let highest = huge
        .filter(|angle| angle.is_finite())
        .map(|angle| numbers::sin(angle).abs());
    assert!(highest.fold(0.0, f32::max) <= 1.000_001);
    assert_eq!(
        (numbers::sin(0.0), numbers::exp(0.0), numbers::ln(1.0)),
        (0.0, 1.0, 0.0)
    );
}

#[test]
fn random_numbers_repeat_and_are_spread_evenly() {
    let count = 100_000;
    let all: Vec<f32> = (0..count)
        .map(|place| numbers::rand(place as f32, 3.0))
        .collect();
    assert!(all.iter().all(|value| (0.0..1.0).contains(value)));
    let mut shelves = [0; 10];
    for value in &all {
        shelves[(value * 10.0) as usize] += 1;
    }
    assert!(
        shelves.iter().all(|shelf| (9_500..10_500).contains(shelf)),
        "{shelves:?}"
    );
    // Соседние числа и соседние зёрна не похожи.
    let alike = all
        .windows(2)
        .filter(|pair| (pair[0] - pair[1]).abs() < 0.01)
        .count();
    assert!((1_500..2_500).contains(&alike), "{alike}");
    assert_ne!(numbers::rand(1.0, 3.0), numbers::rand(1.0, 4.0));
    assert_eq!(numbers::rand(0.0, -0.0), numbers::rand(-0.0, 0.0));
    // Линия шума проходит без скачков.
    let noise = formula("noise(value)", Kind::Number);
    let height = |place: f32| noise.now(&Pair(place, 0.0)).parts()[0];
    let steps = (0..10_000)
        .map(|step| (height(step as f32 * 0.01) - height(step as f32 * 0.01 + 0.01)).abs());
    assert!(steps.fold(0.0, f32::max) < 0.04);
}

/// Ответы версии 1 до бита. Если тест упал, ответы старых проектов сдвинулись: нужна новая версия языка, а не
/// новые числа здесь.
#[test]
fn answers_are_fixed_forever() {
    let mut mixed: u32 = 0x811C_9DC5;
    let mut dice = Dice(20_261_226);
    let mut write = |answer: f32| {
        // Два нуля — один ответ.
        let bits = if answer == 0.0 { 0 } else { answer.to_bits() };
        mixed = (mixed ^ bits).wrapping_mul(0x0100_0193);
    };
    for _ in 0..400 {
        let formula = formula(&dice.formula(3), Kind::Number);
        for one in HARD {
            write(formula.now(&Pair(one, 1.7)).parts()[0]);
        }
    }
    assert_eq!(Version::CURRENT.number(), 1);
    assert_eq!(format!("{mixed:08x}"), "fae1f789");
}

#[test]
fn a_formula_of_a_future_version_is_not_guessed() {
    assert_eq!(
        Version::known(Version::CURRENT.number()),
        Some(Version::CURRENT)
    );
    assert_eq!(Version::known(0), None);
    assert_eq!(Version::known(Version::CURRENT.number() + 1), None);
}

#[test]
fn known_things_are_counted_in_advance_and_same_things_once() {
    let size = |text: &str| formula(text, Kind::Number).graph.ops.len();
    assert_eq!(size("sin(1) * 3 + noise(5)"), 1);
    assert_eq!(
        size("sin(time) * sin(time)"),
        size("let s = sin(time); s * s")
    );
    assert_eq!(
        size("Width * 2 + 2 * Width"),
        size("let w = 2 * Width; w + w")
    );
    // Лишнее имя ни о чём не спрашивает.
    let formula = formula("let unused = place.x * Width; time", Kind::Number);
    assert_eq!(formula.inputs(), [Input::Time]);
}

/// Пачки отвечают до бита так же, как счёт поодиночке, при любой длине и любом наборе своих входов.
#[test]
fn batches_answer_exactly_like_one_by_one() {
    let mut dice = Dice(99);
    let mut room = Room::default();
    for round in 0..300 {
        let formula = formula(&dice.formula(4), Kind::Number);
        let count = [1, 7, 255, 256, 257, 700][round % 6];
        let values: Vec<f32> = (0..count).map(|place| place as f32 * 0.37 - 20.0).collect();
        for lanes in [vec![Input::Own { part: 0 }], vec![], vec![Input::Time]] {
            let batch = Batch::new(&formula, &lanes);
            let mut answers = vec![7.0; count];
            let given: Vec<&[f32]> = lanes.iter().map(|_| values.as_slice()).collect();
            batch
                .run(&mut room, &Pair(2.5, 1.25), &given, &mut [&mut answers])
                .unwrap();
            for (value, answer) in values.iter().zip(&answers) {
                let around = match lanes.first() {
                    Some(Input::Time) => Pair(2.5, *value),
                    Some(_) => Pair(*value, 1.25),
                    None => Pair(2.5, 1.25),
                };
                let alone = Mixed(around, 1.25, lanes.first() == Some(&Input::Time));
                assert_eq!(answer.to_bits(), formula.now(&alone).parts()[0].to_bits());
            }
        }
    }
}

/// Как [`Pair`], но своим у элемента бывает только время, а зерно и ссылки прежние.
struct Mixed(Pair, f32, bool);

impl Surroundings for Mixed {
    fn input(&self, input: Input) -> f32 {
        match input {
            Input::Own { .. } => self.0.0,
            Input::Time if self.2 => self.0.1,
            _ => self.1,
        }
    }

    fn read(&self, number: usize, part: usize, seconds: f32) -> f32 {
        self.0.read(number, part, seconds)
    }
}

#[test]
fn wrong_lanes_are_refused_and_answers_stay() {
    let formula = formula("value * 2", Kind::Number);
    let batch = Batch::new(&formula, &[Input::Own { part: 0 }]);
    let mut answers = [7.0; 3];
    let mut room = Room::default();
    for lanes in [&[&[1.0f32; 2][..]][..], &[], &[&[1.0; 3], &[1.0; 3]]] {
        let refused = batch.run(&mut room, &Studio, lanes, &mut [&mut answers]);
        assert_eq!(refused, Err(WrongLanes));
        assert_eq!(answers, [7.0; 3]);
    }
    assert_eq!(
        batch.run(&mut room, &Studio, &[&[]], &mut [&mut []]),
        Ok(())
    );
}

#[test]
fn a_knob_at_another_moment_stays_off_the_card() {
    let late = formula("Width.at(time - 1)", Kind::Number);
    let refused = late.wgsl("f", OtherMoments::Unknown);
    assert_eq!(refused, Err(wgsl::NotOnCard::ReadsAnotherMoment));
    let plain = formula("Width - 1", Kind::Number);
    assert!(plain.wgsl("f", OtherMoments::Unknown).is_ok());
    // Когда движение в видеопамяти есть, его читают по месту в списке.
    assert_eq!(late.other_moments(), [(0, 0)]);
    let text = late.wgsl("f", OtherMoments::ReadBy("moved")).unwrap();
    assert!(text.contains("moved(0u, v"), "{text}");
}

#[test]
fn copies_have_a_number_and_ordinary_controls_do_not() {
    let per_copy = Words {
        repeats: Repeats::PerCopy,
        ..words(Kind::Number)
    };
    let made = |text| Formula::new(text, &per_copy, Version::CURRENT);
    let wave = made("index * 10 + count").unwrap();
    assert!(wave.differs_per_copy());
    assert_eq!(wave.now(&Studio).parts(), [82.0]);
    assert!(!made("count * 2").unwrap().differs_per_copy());
    let (_, text) = mistake("index * 10");
    assert!(text.contains("where copies differ"), "{text}");
    let nearly = made("indx * 10").unwrap_err().to_string();
    assert!(nearly.contains("index"), "{nearly}");
}

#[test]
fn every_function_in_the_help_works_as_written() {
    let examples: HashMap<&str, &str> = [
        ("shake", "shake(3, 10)"),
        ("mix", "mix(1, 2, 0.5)"),
        ("clamp", "clamp(time, 0, 1)"),
        ("smoothstep", "smoothstep(0, 1, time)"),
        ("min", "min(1, time)"),
        ("max", "max(1, time)"),
        ("atan2", "atan2(1, time)"),
        ("pow", "pow(time, 2)"),
        ("length", "length(place)"),
        ("vec2", "vec2(1, 2).x"),
        ("vec3", "vec3(1, 2, 3).z"),
        ("vec4", "vec4(1, 2, 3, 4).a"),
    ]
    .into();
    for function in FUNCTIONS {
        let usual = format!("{}(time)", function.name);
        number(examples.get(function.name).copied().unwrap_or(&usual));
        assert!(function.usage.starts_with(function.name) && !function.about.is_empty());
    }
}

/// Повторимые случайные формулы.
struct Dice(u32);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as usize % limit
    }

    fn formula(&mut self, depth: u32) -> String {
        if depth == 0 {
            return ["value", "time", "Width", "0.5", "3", "seed"][self.below(6)].to_owned();
        }
        let pattern = [
            "(A + B)",
            "(A - B)",
            "A * B",
            "(A / B)",
            "(A % B)",
            "sin(A)",
            "exp(A * 0.1)",
            "ln(A)",
            "sqrt(A)",
            "atan2(A, B)",
            "min(A, B)",
            "clamp(A, 0, B)",
            "mix(A, B, 0.3)",
            "noise(A)",
            "rand(A)",
            "pow(A, B)",
            "abs(A)",
            "round(A)",
            "(if A < B { A } else { B })",
            "(if A == B && A >= 1 { 1 } else { B })",
        ][self.below(20)];
        let (one, two) = (self.formula(depth - 1), self.formula(depth - 1));
        pattern.replace('B', &two).replace('A', &one)
    }
}

/// Ручной замер: `cargo test --release -p formula -- --ignored --nocapture speed`
#[test]
#[ignore = "замер скорости"]
fn speed_of_one_knob_and_of_many_copies() {
    let text = "let share = value / 100000; let angle = share * 150 + time * 0.2; \
                sin(angle) * (80 + floor(share * 24) * 36) + noise(value) * exp(-share) * clamp(time - share, 0, 1)";
    let formula = formula(text, Kind::Number);
    let middle = |mut act: Box<dyn FnMut() + '_>| {
        let mut times: Vec<_> = (0..200)
            .map(|_| {
                let started = std::time::Instant::now();
                act();
                started.elapsed()
            })
            .collect();
        times.sort_unstable();
        times[100]
    };
    let values: Vec<f32> = (0..100_000).map(|place| place as f32).collect();
    let mut answers = vec![0.0; values.len()];
    let (mut room, batch) = (
        Room::default(),
        Batch::new(&formula, &[Input::Own { part: 0 }]),
    );
    let many = middle(Box::new(|| {
        batch
            .run(&mut room, &Pair(1.0, 2.0), &[&values], &mut [&mut answers])
            .unwrap()
    }));
    let thousand = middle(Box::new(|| {
        for place in 0..1_000 {
            std::hint::black_box(formula.now(&Pair(place as f32, 2.0)));
        }
    }));
    let operations = formula.graph.ops.len();
    println!("операций {operations}: сто тысяч копий {many:?}, тысяча ручек {thousand:?}");
}
