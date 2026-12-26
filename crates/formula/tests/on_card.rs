//! Процессор и видеокарта считают одну формулу одинаково. Пока этот тест цел, в язык не попадёт ничего, что
//! видеокарта не умеет.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use formula::{
    Batch, Formula, Input, Kind, Repeats, Room, Surroundings, Version, Words,
    wgsl::{LIBRARY, OtherMoments},
};
use gpu::{ComputeSpec, Dispatch, Gpu, Purpose, Slice, Validation};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

struct Around;

impl Surroundings for Around {
    fn input(&self, input: Input) -> f32 {
        match input {
            Input::Time => 1.7,
            _ => 5.0,
        }
    }

    fn read(&self, _: usize, _: usize, _: f32) -> f32 {
        0.0
    }
}

fn formula(text: &str) -> Formula {
    let words = Words {
        own: Kind::Number,
        references: &[],
        repeats: Repeats::Once,
    };
    Formula::new(text, &words, Version::CURRENT).expect(text)
}

/// Ответы видеокарты на все формулы сразу: сначала ответы первой, потом второй и так далее.
fn on_card(gpu: &Gpu, formulas: &[Formula], values: &[f32]) -> Vec<f32> {
    let functions: String = (0..)
        .zip(formulas)
        .map(|(number, formula)| {
            let name = format!("f{number}");
            formula.wgsl(&name, OtherMoments::Unknown).unwrap()
        })
        .collect();
    let calls: String = (0u32..)
        .zip(formulas)
        .map(|(number, formula)| {
            let inputs = formula.inputs().iter().map(|input| match input {
                Input::Own { .. } => "values[id.x]".to_owned(),
                // Число битами, чтобы не округлить его ещё раз при записи.
                other => format!("bitcast<f32>({}u)", Around.input(*other).to_bits()),
            });
            let inputs: Vec<String> = inputs.collect();
            let count = values.len();
            format!(
                "answers[{number}u * {count}u + id.x] = f{number}({})[0];\n",
                inputs.join(", ")
            )
        })
        .collect();
    let count = values.len();
    let wgsl = format!(
        "{LIBRARY}{functions}
@group(0) @binding(0) var<storage, read> values: array<f32>;
@group(0) @binding(1) var<storage, read_write> answers: array<f32>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {{
    if id.x >= {count}u {{ return; }}
{calls}}}"
    );
    let spec = ComputeSpec {
        label: "formulas",
        wgsl: &wgsl,
        entry: "main",
    };
    let pipeline = gpu.create_compute_pipeline(&spec).unwrap();
    let bytes = |numbers: usize| (numbers * size_of::<f32>()) as u64;
    let given = gpu.create_storage(Purpose::Table, bytes(count)).unwrap();
    let size = bytes(count * formulas.len());
    let answers = gpu.create_storage(Purpose::Table, size).unwrap();
    let whole = |buffer| Slice { buffer, offset: 0 };
    let mut computation = gpu.computation().unwrap();
    let written: Vec<u8> = values
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect();
    computation.write(whole(&given), &written).unwrap();
    let work = Dispatch {
        pipeline: &pipeline,
        textures: &[],
        buffers: &[&given, &answers],
        parameters: &[],
        groups: [count.div_ceil(64) as u32, 1, 1],
    };
    computation.dispatch(&work).unwrap();
    let copy = computation.download(whole(&answers), size).unwrap();
    let submission = computation.submit().unwrap();
    let read = copy.read(gpu, submission, WAIT).unwrap();
    let numbers = read.as_chunks::<4>().0.iter();
    numbers.map(|four| f32::from_ne_bytes(*four)).collect()
}

fn on_processor(formulas: &[Formula], values: &[f32]) -> Vec<f32> {
    let mut room = Room::default();
    let mut all = Vec::new();
    for formula in formulas {
        let mut answers = vec![0.0; values.len()];
        Batch::new(formula, &[Input::Own { part: 0 }])
            .run(&mut room, &Around, &[values], &mut [&mut answers])
            .unwrap();
        all.extend(answers);
    }
    all
}

/// Самое большое расхождение и где оно. `share` — от самого ответа, но не мельче единицы.
fn compare(texts: &[&str], values: &[f32], allowed: f32) {
    let gpu = Gpu::headless(Validation::Strict).expect("для проверки нужен Vulkan 1.3");
    let formulas: Vec<Formula> = texts.iter().map(|text| formula(text)).collect();
    let (card, processor) = (
        on_card(&gpu, &formulas, values),
        on_processor(&formulas, values),
    );
    for (place, (card, processor)) in card.iter().zip(&processor).enumerate() {
        let (text, value) = (texts[place / values.len()], values[place % values.len()]);
        let miss = (card - processor).abs() / processor.abs().max(1.0);
        assert!(
            miss <= allowed,
            "{text} при {value:e}: видеокарта {card:e}, процессор {processor:e}"
        );
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn ordinary_numbers_give_the_same_answers() {
    let values: Vec<f32> = (0..4_000).map(|step| step as f32 * 0.013 - 26.0).collect();
    let texts = [
        "value * 0.5 + 20",
        "sin(value * 3) * cos(value) + value",
        "tan(value * 0.05)",
        "exp(-abs(value) * 0.3) * 100",
        "ln(abs(value) + 1) * sqrt(abs(value))",
        "atan2(value, 3) + atan2(-2, value)",
        "pow(abs(value) + 0.1, 0.7) + pow(value, 3) * 0.001",
        "noise(value) * 50 + shake(3, 20)",
        "clamp(value, -3, time) + smoothstep(-5, 5, value) * 9",
        "mix(value, time, 0.3) + min(value, 1) - max(value, time)",
        "let a = value / 7; if a < time { a * a } else { time * time + a - time }",
        "fract(value * 0.25 + 0.001) + value % 2.7",
    ];
    // Тысячная доля точки кадра глазу не видна, а складывать и умножать разом видеокарта вправе.
    compare(&texts, &values, 2e-4);
}

/// Случайные числа — целые внутри, поэтому совпадают до бита на любой видеокарте.
#[test]
fn random_numbers_are_exactly_the_same() {
    let values: Vec<f32> = (0..10_000).map(|step| step as f32 - 5_000.0).collect();
    compare(
        &["rand(value)", "rand(value * 0.5)", "floor(value * 0.5)"],
        &values,
        0.0,
    );
}

#[test]
fn hard_numbers_give_the_same_answers() {
    let values = [
        0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        1e-3,
        -1e-3,
        1e-30,
        100.25,
        -1000.75,
        4_194_303.5,
        4_194_304.0,
        1e20,
        -1e30,
        f32::MAX,
        f32::MIN,
    ];
    let texts = [
        "1 / value",
        "value / 0",
        "value % 0",
        "0 / value",
        "sqrt(value)",
        "ln(value)",
        "exp(value)",
        "pow(value, 0.5)",
        "pow(value, -1)",
        "atan2(value, 0)",
        "atan2(0, value)",
        "value * value",
        "(value * value) / (value * value)",
        "floor(value) + ceil(value * 0.001)",
        "sign(value) * 2",
        "if value == 0 { 1 } else { 2 }",
        "rand(value)",
    ];
    compare(&texts, &values, 2e-4);
    // У огромного угла волн уже не различить: договорились о нуле.
    let huge = [4_194_304.0, -1e7, 1e20, -1e30, f32::MAX];
    compare(&["sin(value)", "cos(value)"], &huge, 0.0);
}
