//! Склейка эффектов в проходы.
use super::{
    bench::{Bench, apply},
    *,
};
use crate::{
    error::EngineError,
    render::effects,
    test_support::effect,
    timeline::{BlendMode, VideoEffect, VisualStyle},
};
use gpu::{EmbeddedShader, ShaderOrigin};
use std::time::{Duration, SystemTime};

fn offline() -> Bench {
    Bench::new(RenderPace::Offline, ShaderOrigin::Embedded)
}

fn grade() -> Vec<VideoEffect> {
    vec![
        effect(
            "color_adjust",
            &[
                ("contrast", 30.0),
                ("highlights", -40.0),
                ("shadows", 50.0),
                ("temperature", 40.0),
                ("tint", -30.0),
            ],
        ),
        effect("tint", &[("strength", 40.0)]),
        effect(
            "chroma_key",
            &[("hue", 120.0), ("similarity", 25.0), ("softness", 20.0)],
        ),
        // Тот же эффект второй раз, с другими значениями.
        effect("color_adjust", &[("contrast", -20.0)]),
        effect("vignette", &[("strength", 80.0)]),
    ]
}

/// Главное обещание склейки: проход один, а картинка та же, что по одному эффекту.
#[test]
fn colour_effects_share_one_pass_and_look_the_same() {
    // Живой режим рисует первый кадр по одному и не ждёт сборки.
    let mut live = Bench::new(RenderPace::Live, ShaderOrigin::Embedded);
    let separate = live.effects(&grade());
    assert_eq!((separate.passes, separate.failures.len()), (5, 0));
    let fused = live.wait_for_fusion(&grade(), 1);
    assert!(separate.largest_gap(&fused) <= 1);
    let exported = offline().effects(&grade());
    assert_eq!(exported.passes, 1);
    assert_eq!(exported.pixels, fused.pixels);
    let untouched = offline().effects(&[]);
    assert_eq!(untouched.passes, 0);
    assert!(untouched.largest_gap(&fused) > 40, "эффекты не сработали");
}

/// Размытию нужна готовая картинка. То, что идёт после него, остаётся в его же проходе.
#[test]
fn effects_that_look_around_start_a_new_pass() {
    let mut list = grade();
    list.insert(2, effect("gaussian_blur", &[("radius", 3.0)]));
    let mut bench = offline();
    // Цвет и тон — размытие вбок — размытие вниз со всем остальным.
    assert_eq!(bench.effects(&list).passes, 3);
    let sharpened = [
        effect("sharpen", &[("strength", 100.0)]),
        effect("monochrome", &[]),
        effect("flip_horizontal", &[]),
    ];
    let drawn = bench.effects(&sharpened);
    // Готовая картинка сперва переводится в вид, который просит резкость.
    assert_eq!((drawn.passes, drawn.failures.len()), (3, 0));
}

/// Слой вполсилы — середина между нетронутой картинкой и обработанной, без лишнего прохода.
#[test]
fn layer_strength_joins_the_same_pass() {
    let mut bench = offline();
    let mono = [effect("monochrome", &[])];
    let (plain, full) = (bench.effects(&[]), bench.effects(&mono));
    let half = bench.draw(|chain, passes, graph, picture| {
        let style = VisualStyle::default();
        apply(chain, passes, graph, &mono, &style);
        let blend = effects::strength(picture, None, 0.5, BlendMode::Normal);
        chain.push(passes, graph, blend).unwrap();
    });
    assert_eq!(half.passes, 1);
    for ((plain, full), half) in plain.pixels.iter().zip(&full.pixels).zip(&half.pixels) {
        let middle = (u16::from(*plain) + u16::from(*full)).div_ceil(2) as u8;
        assert!(half.abs_diff(middle) <= 1);
    }
}

const fn custom(file: &'static str, text: &'static str) -> EmbeddedShader {
    EmbeddedShader { file, text }
}

/// Два независимых эффекта с одинаковыми именами внутри, один ещё и с именем помощника рендера.
const HALVE_RED: EmbeddedShader = custom(
    "halve_red.wgsl",
    "struct Params { amount: f32 } const factor = 0.5;
fn change(color: vec4f, amount: f32) -> vec4f { return vec4f(color.r * factor * amount, color.gba); }
fn pixel(color: Screen, at: Place, p: Params) -> Screen { return change(color, p.amount); }",
);
const NO_GREEN: EmbeddedShader = custom(
    "no_green.wgsl",
    "const factor = 0.0;
fn luminance(color: vec3f) -> f32 { return color.g * factor; }
fn change(color: vec4f) -> vec4f { return vec4f(color.r, luminance(color.rgb), color.b, color.a); }
fn pixel(color: Screen, at: Place) -> Screen { return change(color); }",
);

fn halve_red() -> Step {
    Step::new("Halve red", HALVE_RED, vec![("amount", Value::One(1.0))])
}

fn no_green() -> Step {
    Step::new("No green", NO_GREEN, Vec::new())
}

#[test]
fn effects_with_equal_names_inside_do_not_disturb_each_other() {
    let mut bench = offline();
    let plain = bench.effects(&[]);
    let drawn = bench.steps(vec![halve_red(), no_green(), halve_red()]);
    assert_eq!((drawn.passes, drawn.failures.len()), (1, 0));
    for (before, after) in plain.pixels.chunks(4).zip(drawn.pixels.chunks(4)) {
        assert!(after[0].abs_diff(before[0] / 4) <= 1);
        assert_eq!(after[1], 0);
        assert_eq!(after[2..], before[2..]);
    }
}

/// Негодный эффект называет себя и выпадает, остальные продолжают работать.
#[test]
fn a_broken_effect_drops_out_alone() {
    let broken = [
        (
            custom(
                "typo.wgsl",
                "fn pixel(color: Screen, at: Place) -> Screen { return colour; }",
            ),
            Vec::new(),
            "typo.wgsl",
        ),
        (
            custom("empty.wgsl", "fn helper() {}"),
            Vec::new(),
            "no main function",
        ),
        (NO_GREEN, vec![("amount", Value::One(1.0))], "amount"),
        (HALVE_RED, Vec::new(), "никто не управляет"),
        (HALVE_RED, vec![("amount", Value::Two([1.0; 2]))], "amount"),
    ];
    for pace in [RenderPace::Offline, RenderPace::Live] {
        let mut bench = Bench::new(pace, ShaderOrigin::Embedded);
        let expected = bench.steps(vec![halve_red(), no_green()]);
        for (shader, parameters, reason) in &broken {
            // Второй кадр берёт ошибку из памяти и рисует то же самое.
            for _ in 0..2 {
                let broken = Step::new("Broken", *shader, parameters.clone());
                let drawn = bench.steps(vec![halve_red(), broken, no_green()]);
                let [error @ EngineError::Shader { .. }] = &drawn.failures[..] else {
                    panic!("{:?}", drawn.failures)
                };
                let text = error.to_string();
                assert!(text.contains(reason), "{text}");
                assert!(drawn.largest_gap(&expected) <= 1);
            }
        }
    }
}

/// Правка файла эффекта видна и в склеенной цепочке; ошибка в нём её не портит.
#[test]
fn an_effect_edited_on_disk_changes_the_fused_chain() {
    let folder = std::env::temp_dir().join(format!("fasticut-fusion-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let write = |shader: EmbeddedShader, text: &str, minute: u64| {
        let path = folder.join(shader.file);
        std::fs::write(&path, text).unwrap();
        // Время правки задаём сами: часы файловой системы могут не успеть сдвинуться.
        let saved = SystemTime::now() + Duration::from_secs(minute * 60);
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(saved).unwrap();
    };
    let screen = custom("output.wgsl", include_str!("../shaders/output.wgsl"));
    for shader in [
        COMMON,
        crate::render::passes::INPUTS,
        crate::render::tables::HELPERS,
        screen,
        HALVE_RED,
        NO_GREEN,
    ] {
        write(shader, shader.text, 0);
    }
    let mut bench = Bench::new(RenderPace::Offline, ShaderOrigin::Folder(folder.clone()));
    let draw = |bench: &mut Bench| bench.steps(vec![halve_red(), no_green()]);
    let first = draw(&mut bench);
    assert!(!bench.passes.reload_changed());
    let save = |bench: &mut Bench, text: &str, minute| {
        write(HALVE_RED, text, minute);
        std::thread::sleep(Duration::from_millis(300));
        bench.passes.reload_changed()
    };
    let no_red = HALVE_RED.text.replace("factor = 0.5", "factor = 0.0");
    assert!(save(&mut bench, &no_red, 1));
    let edited = draw(&mut bench);
    assert_eq!(edited.passes, 1);
    assert!(edited.pixels.chunks(4).all(|pixel| pixel[0] == 0));
    assert!(!save(&mut bench, "fn pixel(", 2));
    assert_eq!(draw(&mut bench).pixels, edited.pixels);
    // Эффект стал другого вида: теперь он смотрит на соседей, и проходов уже два.
    let around = "struct Params { amount: f32 }
fn area(picture: AnyPicture, at: Place, p: Params) -> AsStored {
    return look(picture, at.uv + at.texel) * p.amount;
}";
    assert!(save(&mut bench, around, 3));
    let shifted = bench.steps(vec![no_green(), halve_red()]);
    assert_eq!((shifted.passes, shifted.failures.len()), (2, 0));
    assert!(save(&mut bench, HALVE_RED.text, 4));
    assert_eq!(draw(&mut bench).pixels, first.pixels);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Картинок на входе одного прохода не бывает больше, чем разрешает драйвер.
#[test]
fn a_chain_with_many_pictures_is_split() {
    let mut bench = offline();
    let drawn = bench.draw(|chain, passes, graph, picture| {
        for _ in 0..30 {
            let blend = effects::strength(picture, None, 0.5, BlendMode::Normal);
            chain.push(passes, graph, blend).unwrap();
        }
    });
    assert_eq!((drawn.passes, drawn.failures.len()), (3, 0));
    let plain = bench.effects(&[]);
    assert!(drawn.largest_gap(&plain) <= 1);
}
