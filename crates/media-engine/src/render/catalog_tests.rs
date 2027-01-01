//! Эффекты из описания: рендер видит их впервые и ничего о них не знает.
use super::{
    fusion::bench::{Bench, Drawn, SIZE},
    fusion::{LOOP_BUDGET, RenderPace},
};
use crate::{
    effect_cost::EffectCost,
    error::EngineError,
    render::trial::{TrialFailure, try_out},
    test_support::{effect, gpu, not_checked},
    time::MediaTime,
    timeline::{PixelSize, VideoEffect},
};
use effect_catalog::{Effect, EffectFiles, Settings};
use gpu::ShaderOrigin;
use property::{Id, KnobValue};
use std::{sync::Arc, time::Duration};

const FLARE: &str = include_str!("../../../effect-catalog/samples/anamorphic-flare/effect.toml");

pub(super) fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

pub(super) fn offline() -> Bench {
    Bench::new(RenderPace::Offline, ShaderOrigin::Embedded)
}

fn flare() -> Settings {
    macro_rules! shader {
        ($name:literal) => {
            (
                $name,
                include_str!(concat!(
                    "../../../effect-catalog/samples/anamorphic-flare/",
                    $name
                )),
            )
        };
    }
    let shaders = [
        shader!("bright.wgsl"),
        shader!("streak.wgsl"),
        shader!("star.wgsl"),
        shader!("compose.wgsl"),
    ];
    Settings::new(Arc::new(
        Effect::from_files(EffectFiles::new(FLARE, shaders)).unwrap(),
    ))
}

/// Эффект из одного файла; `rest` — ручки и поля прохода.
pub(super) fn single(shader: &str, knobs: &str, pass: &str) -> Settings {
    let description = format!(
        "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
         category = \"Test\"\n{knobs}\n[[pass]]\nshader = \"probe.wgsl\"\n{pass}\n"
    );
    let files = EffectFiles::new(&description, [("probe.wgsl", shader)]);
    Settings::new(Arc::new(Effect::from_files(files).unwrap()))
}

pub(super) fn knob(name: &str, fields: &str) -> String {
    format!("[[knob]]\nid = \"{name}\"\nname = \"Knob\"\nabout = \"Test\"\n{fields}\n")
}

/// Эффект, который рисуется целиком.
fn light(settings: Settings) -> VideoEffect {
    VideoEffect::Catalog {
        settings,
        cost: EffectCost::BUILT_IN,
        head_start: MediaTime::ZERO,
        past: None,
    }
}

pub(super) fn draw(bench: &mut Bench, settings: &Settings) -> Drawn {
    let drawn = bench.effects(&[light(settings.clone())]);
    assert!(drawn.failures.is_empty(), "{:?}", drawn.failures);
    drawn
}

pub(super) fn failure(bench: &mut Bench, settings: Settings) -> String {
    let untouched = bench.effects(&[]);
    let drawn = bench.effects(&[light(settings)]);
    assert_eq!(
        drawn.pixels, untouched.pixels,
        "негодный эффект не виден вовсе"
    );
    let [EngineError::Shader { file, fault }] = &drawn.failures[..] else {
        panic!("{:?}", drawn.failures);
    };
    format!("{file}: {fault}")
}

pub(super) fn pixel(drawn: &Drawn, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * SIZE.width + x) * 4) as usize;
    drawn.pixels[start..start + 4].try_into().unwrap()
}

/// Шейдер, который заливает картинку ответом `color`.
pub(super) fn answer(fields: &str, color: &str) -> String {
    format!(
        "struct Params {{ {fields} }}
fn pixel(color: Screen, at: Place, p: Params) -> Screen {{ return vec4f({color}, 1.0); }}"
    )
}

/// Несколько проходов, уменьшенный холст, картинка до эффекта и необязательный проход.
#[test]
fn an_effect_the_renderer_has_never_seen_is_drawn() {
    let mut bench = offline();
    let plain = bench.effects(&[]);
    let round = draw(&mut bench, &flare());
    assert!(round.largest_gap(&plain) > 5, "бликов не видно");
    let blades = KnobValue::Choice(id("blades"));
    let blades = flare().with_value(id("shape"), &blades).unwrap();
    let star = draw(&mut bench, &blades);
    assert_eq!(star.passes, round.passes + 1);
    assert!(star.largest_gap(&round) > 0);
}

#[test]
fn knobs_reach_the_shader_in_its_own_units() {
    let mut bench = offline();
    let mut seen = |settings: &Settings| pixel(&draw(&mut bench, settings), 10, 10);
    let numbers = [
        knob(
            "share",
            "type = \"float\"\nunit = \"percent\"\ndefault = 20\nslider = [0, 100]",
        ),
        // 90° — это π/2.
        knob(
            "turn",
            "type = \"float\"\nunit = \"degrees\"\ndefault = 90\nslider = [0, 360]",
        ),
        knob("is-on", "type = \"boolean\"\ndefault = true"),
    ];
    let shader = answer(
        "is_on: f32, turn: f32, share: f32",
        "p.share, p.turn / 3.14159265, p.is_on * 0.6",
    );
    assert_eq!(
        seen(&single(&shader, &numbers.concat(), "")),
        [51, 128, 153, 255]
    );

    let choice = knob(
        "shape",
        "type = \"enum\"\ndefault = \"star-six\"\n\
         options = [{ id = \"round\", name = \"R\" }, { id = \"star-six\", name = \"S\" }]",
    );
    let shader = answer(
        "shape: f32",
        "vec3f(select(0.0, 1.0, p.shape == SHAPE_STAR_SIX))",
    );
    assert_eq!(seen(&single(&shader, &choice, "")), [255; 4]);

    let color = |space: &str| {
        knob(
            "tone",
            &format!("type = \"color\"\nspace = \"{space}\"\ndefault = \"#ff8040\""),
        )
    };
    let screen = single(&answer("tone: vec3f", "p.tone"), &color("screen"), "");
    assert_eq!(seen(&screen), [255, 128, 64, 255]);
    // Свет: тот же цвет, если вернуть ему кривую экрана.
    let decoded = answer("tone: vec3f", "pow(p.tone, vec3f(1.0 / 2.4))");
    assert_eq!(
        seen(&single(&decoded, &color("light"), "")),
        [255, 128, 64, 255]
    );

    // Постоянная прохода и место в долях кадра.
    let point = knob("spot", "type = \"point\"\ndefault = [0.2, 0.4]");
    let shader = answer("spot: vec2f, level: f32", "p.spot, p.level");
    let fixed = single(&shader, &point, "values = { level = 0.6 }");
    assert_eq!(seen(&fixed), [51, 102, 153, 255]);
}

/// Длина в пикселях проекта на маленьком холсте становится короче во столько же раз.
#[test]
fn lengths_follow_the_canvas_of_the_pass() {
    let mut bench = offline();
    let length = knob(
        "size",
        "type = \"float\"\nunit = \"pixels\"\ndefault = 40\nslider = [0, 100]",
    );
    let shader = answer("size: f32", "vec3f(p.size / 100.0)");
    let mut level = |canvas: &str| {
        let drawn = draw(&mut bench, &single(&shader, &length, canvas));
        f32::from(pixel(&drawn, 30, 20)[0]) / 255.0
    };
    assert!((level("") - 0.4).abs() < 0.01);
    assert!((level("canvas = 0.5") - 0.2).abs() < 0.01);
    // 40 → 20 → 10: только тогда длина укладывается в 16.
    assert!((level("canvas = { knob = \"size\", most = 16 }") - 0.1).abs() < 0.01);
}

/// Mix есть у любого эффекта, и сам эффект о нём не знает.
#[test]
fn mix_fades_the_whole_effect() {
    let mut bench = offline();
    let mix = |settings: &Settings, percent: f32| {
        settings.with_value(id("mix"), &percent.into()).unwrap()
    };
    let plain = bench.effects(&[]);
    for settings in [flare(), {
        let VideoEffect::Catalog { settings: blur, .. } =
            effect("gaussian_blur", &[("radius", 9.0)])
        else {
            panic!("размытие описано в каталоге");
        };
        blur
    }] {
        let full = draw(&mut bench, &settings);
        let none = draw(&mut bench, &mix(&settings, 0.0));
        assert_eq!((none.passes, &none.pixels), (0, &plain.pixels));
        let half = draw(&mut bench, &mix(&settings, 50.0));
        let channels = plain.pixels.iter().zip(&full.pixels).zip(&half.pixels);
        for ((plain, full), half) in channels {
            let (least, most) = (plain.min(full), plain.max(full));
            assert!((least.saturating_sub(1)..=most.saturating_add(1)).contains(half));
        }
        assert!(half.largest_gap(&plain) > 1 && half.largest_gap(&full) > 1);
    }
}

/// Бесконечный цикл заканчивается сам, и заканчивает его именно наш запас оборотов.
///
/// Только на программном Vulkan: если защита не сработает, настоящая видеокарта повиснет
/// вместе с рабочим столом. У программного есть и свой предел, поэтому одного «дождались»
/// мало: шейдер считает обороты, и их не должно быть больше запаса.
#[test]
fn an_endless_loop_ends() {
    if !gpu().is_software() {
        not_checked(
            "бесконечный цикл в эффекте — только на программном Vulkan, настоящая карта повисла бы",
        );
        return;
    }
    let mut bench = offline();
    for body in [
        "loop { x += 1.0; }",
        "while true { x += 1.0; }",
        "for (;;) { for (;;) { x += 1.0; } }",
        // Счётчик, который из-за округления никогда не дойдёт до конца. Драйвер на бумаге
        // насчитывает здесь 84 оборота и выбрасывает другие выходы с известным числом
        // оборотов как лишние.
        "for (var y = 16777216.0; y < 16777300.0; y += 1.0) { x += 1.0; }",
    ] {
        let shader = format!(
            "fn pixel(color: Screen, at: Place) -> Screen {{
    var x = 0.0;
    {body}
    return vec4f(step(100.0, x), step(x, {LOOP_BUDGET}.0), 0.0, 1.0);
}}"
        );
        let drawn = draw(&mut bench, &single(&shader, "", ""));
        assert_eq!(pixel(&drawn, 5, 5), [255, 255, 0, 255], "{body}");
    }
}

/// Отказ до видеокарты, с именем файла и причиной; остальные проходы тоже не рисуются.
#[test]
fn a_wrong_shader_is_named_and_hides_the_whole_effect() {
    let mut bench = offline();
    let strength = knob("strength", "type = \"float\"\ndefault = 1\nslider = [0, 1]");
    let plain = "fn pixel(color: Light, at: Place) -> Light { return color; }";
    let with = |fields: &str| answer(fields, "vec3f(0.5)");
    for (shader, pass, reason) in [
        (
            "fn pixel(color: Light, at: Place) -> Light { return colour; }",
            "",
            "colour",
        ),
        ("fn helper() {}", "", "no main function"),
        (&with("gain: f32"), "", "gain"),
        (&with("strength: vec3f"), "", "strength"),
        (&with("strength: i32"), "", "strength"),
        (&with("mix: f32"), "", "mix"),
        (plain, "with = [\"original\"]", "extra pictures"),
        (
            "fn pixel(color: Light, more: texture_2d<f32>, at: Place) -> Light { return color; }",
            "with = [\"original\"]",
            "as a colour",
        ),
        (
            "fn pixel(color: Light, at: Place) -> Light {
    var many: array<vec4f, 9000>;
    many[u32(at.uv.x * 100.0)] = color;
    return many[7];
}",
            "",
            "bytes per pixel",
        ),
    ] {
        let text = failure(&mut bench, single(shader, &strength, pass));
        assert!(
            text.contains(reason) && text.contains("probe/probe.wgsl"),
            "{text}"
        );
    }

    let shaders = flare().effect().files().shaders.clone();
    let broken = shaders.iter().map(|(name, text)| match name.as_str() {
        "compose.wgsl" => (name.as_str(), "fn pixel("),
        _ => (name.as_str(), text.as_ref()),
    });
    let broken = Effect::from_files(EffectFiles::new(FLARE, broken)).unwrap();
    let text = failure(&mut bench, Settings::new(Arc::new(broken)));
    assert!(text.contains("anamorphic-flare/compose.wgsl"), "{text}");
}

/// Пробе нужно устройство без соседей: замеры времени у него общие.
pub(super) fn own_gpu() -> gpu::Gpu {
    gpu::Gpu::headless(gpu::Validation::Strict).unwrap()
}

/// Проба меряет время по-настоящему, а дорогой эффект рисуется частями и выглядит так же.
#[test]
fn a_tried_effect_knows_its_price_and_long_passes_are_cut() {
    let flare = flare();
    let cost = try_out(&own_gpu(), flare.effect()).unwrap();
    let full = PixelSize {
        width: 1920,
        height: 1080,
    };
    let frame = cost.frame_time(full);
    assert!(
        (Duration::from_micros(1)..Duration::from_secs(60)).contains(&frame),
        "{frame:?}"
    );
    let mut bench = offline();
    let whole = draw(&mut bench, &flare);
    // Такая цена на пробной картинке 64×36 даёт пять полос.
    let costly = VideoEffect::Catalog {
        settings: flare,
        cost: EffectCost::new(0.0, 200_000.0),
        head_start: MediaTime::ZERO,
        past: None,
    };
    let cut = bench.effects(&[costly]);
    assert!(cut.failures.is_empty(), "{:?}", cut.failures);
    assert_eq!(cut.pixels, whole.pixels);
    assert!(cut.submissions > whole.submissions, "{}", cut.submissions);
}

/// Место ошибки названо в файле автора, а не в склеенном тексте, и без приставок к именам.
#[test]
fn a_mistake_is_named_with_its_line_in_the_own_file() {
    let gpu = own_gpu();
    // Перед ошибкой стоит цикл: в него рендер дописывает свою проверку.
    let shader = |mistake: &str| {
        format!(
            "// первая строка\nfn pixel(color: Grade, at: Place) -> Grade {{\n\
             var sum = 0.0;\nfor (var i = 0; i < 3; i++) {{\nsum += 0.1;\n}}\n{mistake}\n\
             return color * sum;\n}}\n"
        )
    };
    for (mistake, words, place) in [
        ("let a = glow;", "`glow`", 7),
        ("let b: vec2f = 1.0;", "vec2", 7),
        ("let c = at.colour;", "`colour`", 7),
        // О результате функции naga знает только, где она начинается.
        ("return color.rgb;", "return", 2),
    ] {
        let broken = single(&shader(mistake), "", "");
        let error = try_out(&gpu, broken.effect()).unwrap_err();
        let TrialFailure::Unfit { line, reason, .. } = error else {
            panic!("виноват код, а не видеокарта: {error}");
        };
        assert_eq!(line, Some(place), "{mistake}: {reason}");
        assert!(
            reason.contains(words) && !reason.contains("m0_"),
            "{reason}"
        );
        assert_eq!(reason.lines().count(), 1, "{reason}");
    }
}

/// Негодный эффект проба не пропускает, а причину называет словами.
#[test]
fn a_broken_effect_does_not_pass_the_trial() {
    let broken = single(
        "fn pixel(color: Grade) -> Grade { return unknown(color); }",
        "",
        "",
    );
    let gpu = own_gpu();
    let error = try_out(&gpu, broken.effect()).unwrap_err();
    let TrialFailure::Unfit { reason, .. } = error else {
        panic!("виноват код, а не видеокарта: {error}");
    };
    assert!(reason.contains("unknown"), "{reason}");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Тяжёлый пункт списка меряется, даже если с завода выбран лёгкий.
#[test]
fn the_trial_finds_the_heaviest_option() {
    let options = "type = \"enum\"\ndefault = \"light\"\noptions = [\n\
                   { id = \"light\", name = \"Light\" }, { id = \"heavy\", name = \"Heavy\" } ]";
    let shader = "struct Params { mode: f32 }
        fn pixel(color: Grade, at: Place, params: Params) -> Grade {
            var sum = 0.0;
            for (var turn = 0; turn < i32(params.mode * 3000.0); turn += 1) {
                sum += fract(sin(f32(turn) + at.uv.x) * 43758.5);
            }
            return vec4f(color.rgb + vec3f(sum * 0.00001), color.a);
        }";
    let settings = single(shader, &knob("mode", options), "");
    let cost = try_out(&own_gpu(), settings.effect()).unwrap();
    // Обычная цена почти нулевая, поэтому полосы здесь — заслуга тяжёлого пункта.
    let huge = PixelSize {
        width: 30_000,
        height: 30_000,
    };
    let by_usual = cost.frame_time(huge).as_secs_f64() / 0.1;
    let bands = f64::from(cost.bands(huge).get());
    assert!(bands > 1.0 && bands > by_usual * 5.0, "{cost:?}");
}

/// Время доходит до шейдера, а у эффекта с отрезанным началом оно не начинается заново.
#[test]
fn every_effect_keeps_its_own_clock() {
    let writes = |channel: &str| {
        let shader = format!(
            "fn pixel(color: Screen, at: Place) -> Screen {{
                var result = color;
                result.{channel} = at.time;
                return result;
            }}"
        );
        single(&shader, "", "")
    };
    let started = |settings: &Settings, seconds: f64| VideoEffect::Catalog {
        settings: settings.clone(),
        cost: EffectCost::BUILT_IN,
        head_start: MediaTime::from_secs_f64(seconds),
        past: None,
    };
    let [red, green] = ["r", "g"].map(writes);
    let mut bench = offline();
    let apart = bench.effects(&[started(&red, 0.25), started(&green, 0.75)]);
    let [r, g, ..] = pixel(&apart, 10, 10);
    assert!(r.abs_diff(64) <= 1 && g.abs_diff(191) <= 1, "{r} {g}");
    assert_eq!(apart.passes, 2, "часы у прохода одни на всех");
    let together = bench.effects(&[started(&red, 0.5), started(&green, 0.5)]);
    let [r, g, ..] = pixel(&together, 10, 10);
    assert!(r.abs_diff(128) <= 1 && g.abs_diff(128) <= 1, "{r} {g}");
    assert_eq!(together.passes, 1);
}
