//! Склейка на готовой картинке, без видео: такие проверки идут и на программном Vulkan.
use super::*;
use crate::{
    error::EngineError,
    render::{
        colour::Picture,
        effects,
        geometry::MaskSpace,
        lut::LutCache,
        mask::MaskCache,
        passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
    },
    test_support::gpu,
    timeline::{BlendMode, ColorAdjust, MaskedEffect, PixelSize, Rgba, VideoEffect, VisualStyle},
};
use gpu::{CanvasPool, EmbeddedShader, Format, Graph, Load, Purpose, ShaderOrigin, Texture};
use std::time::{Duration, Instant, SystemTime};

const SIZE: PixelSize = PixelSize {
    width: 64,
    height: 36,
};

struct Bench {
    passes: Passes,
    picture: Texture,
    canvases: CanvasPool,
}

struct Drawn {
    pixels: Vec<u8>,
    /// Проходов на саму цепочку.
    passes: usize,
    failures: Vec<EngineError>,
}

impl Bench {
    fn new(pace: RenderPace, shaders: ShaderOrigin) -> Self {
        let gpu = gpu();
        // Плавные цвета и полупрозрачный правый край: заметны и сдвиг, и ошибка в альфе.
        let pixels: Vec<u8> = (0..SIZE.height)
            .flat_map(|y| (0..SIZE.width).map(move |x| (x, y)))
            .flat_map(|(x, y)| {
                let alpha = if x < 48 { 255 } else { 128 };
                let color = [x * 4, y * 7, 255 - x * 3].map(|value| value * alpha / 255);
                [color[0] as u8, color[1] as u8, color[2] as u8, alpha as u8]
            })
            .collect();
        let stride = SIZE.width as usize * 4;
        let picture = gpu
            .upload_texture(Purpose::Source, SIZE.into(), Format::Rgba8, &pixels, stride)
            .unwrap();
        Self {
            passes: Passes::new(gpu, shaders, pace),
            picture,
            canvases: CanvasPool::default(),
        }
    }

    /// Рисует цепочку поверх картинки и читает результат.
    fn draw(&mut self, fill: impl FnOnce(&mut Chain, &mut Passes, &mut Graph, Picture)) -> Drawn {
        let gpu = self.passes.gpu().clone();
        let mut graph = Graph::default();
        let picture = Picture::on_screen(graph.external(&self.picture));
        let mut chain = Chain::over(picture, SIZE);
        fill(&mut chain, &mut self.passes, &mut graph, picture);
        let (result, failures) = chain.finish(&mut self.passes, &mut graph).unwrap();
        let screen = gpu
            .create_texture(Purpose::Picture, SIZE.into(), Format::Rgba8)
            .unwrap();
        let target = graph.external(&screen);
        let request = PassRequest {
            label: "To screen",
            shader: Shader::Screen,
            target,
            load: Load::Clear(TRANSPARENT),
            first: result,
            second: None,
            slots: &EMPTY_SLOTS,
        };
        self.passes.add(&mut graph, request).unwrap();
        let report = graph.run(&gpu, &mut self.canvases, |_| {}).unwrap();
        let pixels = crate::test_support::read_texture(&screen).tight();
        Drawn {
            pixels,
            passes: report.executed - 1,
            failures,
        }
    }

    fn effects(&mut self, list: &[VideoEffect]) -> Drawn {
        self.draw(|chain, passes, graph, _| {
            apply(chain, passes, graph, list, &VisualStyle::default());
        })
    }

    fn steps(&mut self, steps: Vec<Step>) -> Drawn {
        self.draw(|chain, passes, graph, _| {
            for step in steps {
                chain.push(passes, graph, step).unwrap();
            }
        })
    }

    /// Рисует, пока фоновая сборка не уменьшит число проходов до `passes`.
    fn wait_for_fusion(&mut self, list: &[VideoEffect], passes: usize) -> Drawn {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let drawn = self.effects(list);
            if drawn.passes == passes {
                return drawn;
            }
            assert!(Instant::now() < deadline, "склеенный шейдер не появился");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Эффекты без масок, пиксель картинки равен пикселю проекта.
fn apply(
    chain: &mut Chain,
    passes: &mut Passes,
    graph: &mut Graph,
    list: &[VideoEffect],
    style: &VisualStyle,
) {
    let list: Vec<_> = list.iter().cloned().map(MaskedEffect::from).collect();
    let mut tools = effects::Tools {
        passes,
        luts: &mut LutCache::default(),
        masks: &mut MaskCache::default(),
        graph,
    };
    let ground = effects::Ground {
        pixels_per_unit: 1.0,
        space: MaskSpace::whole_frame(SIZE),
    };
    effects::apply(chain, &mut tools, &list, style, &ground).unwrap();
}

fn offline() -> Bench {
    Bench::new(RenderPace::Offline, ShaderOrigin::Embedded)
}

fn largest_gap(first: &Drawn, second: &Drawn) -> u8 {
    first
        .pixels
        .iter()
        .zip(&second.pixels)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap()
}

fn grade() -> Vec<VideoEffect> {
    let adjust = ColorAdjust {
        contrast: 0.3,
        highlights: -0.4,
        shadows: 0.5,
        temperature: 0.4,
        tint: -0.3,
    };
    let key = Rgba {
        red: 0,
        green: 255,
        blue: 0,
        alpha: 255,
    };
    vec![
        VideoEffect::ColorAdjust(adjust),
        VideoEffect::Tint { strength: 0.4 },
        VideoEffect::ChromaKey {
            color: key,
            similarity: 0.25,
            softness: 0.2,
        },
        // Тот же эффект второй раз, с другими значениями.
        VideoEffect::ColorAdjust(ColorAdjust {
            contrast: -0.2,
            ..ColorAdjust::default()
        }),
        VideoEffect::Vignette { strength: 0.8 },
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
    assert!(largest_gap(&separate, &fused) <= 1);
    let exported = offline().effects(&grade());
    assert_eq!(exported.passes, 1);
    assert_eq!(exported.pixels, fused.pixels);
    let untouched = offline().effects(&[]);
    assert_eq!(untouched.passes, 0);
    assert!(largest_gap(&untouched, &fused) > 40, "эффекты не сработали");
}

/// Размытию нужна готовая картинка. То, что идёт после него, остаётся в его же проходе.
#[test]
fn effects_that_look_around_start_a_new_pass() {
    let mut list = grade();
    list.insert(2, VideoEffect::GaussianBlur { radius: 3.0 });
    let mut bench = offline();
    // Цвет и тон — размытие вбок — размытие вниз со всем остальным.
    assert_eq!(bench.effects(&list).passes, 3);
    let sharpened = [
        VideoEffect::Sharpen { amount: 1.0 },
        VideoEffect::Monochrome,
        VideoEffect::FlipHorizontal,
    ];
    let drawn = bench.effects(&sharpened);
    // Готовая картинка сперва переводится в вид, который просит резкость.
    assert_eq!((drawn.passes, drawn.failures.len()), (3, 0));
}

/// Слой вполсилы — середина между нетронутой картинкой и обработанной, без лишнего прохода.
#[test]
fn layer_strength_joins_the_same_pass() {
    let mut bench = offline();
    let mono = [VideoEffect::Monochrome];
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
            "нет главной функции",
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
                let [EngineError::Gpu(text)] = &drawn.failures[..] else {
                    panic!("{:?}", drawn.failures)
                };
                assert!(text.contains(reason), "{text}");
                assert!(largest_gap(&drawn, &expected) <= 1);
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
    assert!(largest_gap(&drawn, &plain) <= 1);
}
