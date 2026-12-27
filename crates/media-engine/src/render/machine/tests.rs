//! Инструменты с памятью целиком: описание и шейдеры из папки, расчёт, рисование.
use super::MachineStore;
use crate::{
    effect_cost::EffectCost,
    error::EngineError,
    render::{
        colour::Picture,
        effects,
        fusion::{Chain, RenderPace},
        geometry::MaskSpace,
        lut::LutCache,
        mask::MaskCache,
        object_mask::Objects,
        passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, TRANSPARENT},
        trial::{TrialFailure, try_out},
    },
    test_support::{gpu, read_texture},
    time::MediaTime,
    timeline::{MaskedEffect, Past, PastClock, PastSource, PastStep, PixelSize, VideoEffect},
};
use effect_catalog::{Effect, EffectFiles, Settings};
use gpu::{CanvasPool, Format, Graph, Load, Purpose, ShaderOrigin, Texture};
use property::{Id, KnobValue};
use std::{path::Path, sync::Arc};

/// Эффект из строк описания после обычной шапки.
pub(super) fn effect(rest: &str, shaders: &[(&str, &str)]) -> Arc<Effect> {
    let head = "format_version = 1\nid = \"probe\"\nname = \"Probe\"\nabout = \"Test\"\n\
                category = \"Test\"\n";
    let mut shaders = shaders.to_vec();
    shaders.push((
        "still.wgsl",
        "fn pixel(color: Light, at: Place) -> Light { return color; }",
    ));
    let passes = if rest.contains("[[pass]]") {
        ""
    } else {
        "[[pass]]\nshader = \"still.wgsl\"\n"
    };
    let files = EffectFiles::new(&format!("{head}{rest}{passes}"), shaders);
    Arc::new(Effect::from_files(files).unwrap())
}

/// Образец из папки `samples`: читается с диска так же, как папка пользователя.
fn sample(name: &str) -> Settings {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../effect-catalog/samples");
    let mut shaders = Vec::new();
    for file in std::fs::read_dir(folder.join(name)).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if name.ends_with(".wgsl") {
            shaders.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    let description = std::fs::read_to_string(folder.join(name).join("effect.toml")).unwrap();
    let shaders = shaders
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()));
    let effect = Effect::from_files(EffectFiles::new(&description, shaders)).unwrap();
    Settings::new(Arc::new(effect))
}

fn with(settings: &Settings, knob: &str, value: f32) -> Settings {
    let value = KnobValue::Number(value);
    settings.with_value(Id::new(knob).unwrap(), &value).unwrap()
}

/// Прошлое, где с шага `turns_at` ручки стоят иначе.
#[derive(Clone, Debug)]
struct Story {
    owner: u64,
    first: Settings,
    then: Settings,
    turns_at: u32,
    done: u32,
    wind: [f32; 2],
}

impl Story {
    fn still(settings: &Settings, done: u32) -> Self {
        Self {
            owner: 1,
            first: settings.clone(),
            then: settings.clone(),
            turns_at: 0,
            done,
            wind: [0.0; 2],
        }
    }

    fn at(&self, done: u32) -> Self {
        Self {
            done,
            ..self.clone()
        }
    }
}

impl PastSource for Story {
    fn owner(&self) -> u64 {
        self.owner
    }

    fn print(&self) -> u64 {
        let values = [&self.first, &self.then].map(Settings::values);
        crate::timeline::print_of(&(values, self.turns_at, self.wind))
    }

    fn clock(&self) -> PastClock {
        PastClock {
            done: self.done,
            part: 0.0,
        }
    }

    fn step(&self, number: u32) -> PastStep {
        let settings = if number < self.turns_at {
            &self.first
        } else {
            &self.then
        };
        let pace = settings.effect().machine().unwrap().steps_per_second();
        PastStep {
            settings: settings.clone(),
            seconds: number as f32 / pace as f32,
            wind: self.wind,
            gravity: [0.0, 0.926],
        }
    }
}

/// Картинка, на которую кладут инструмент, и всё, чем её рисуют. Кадр за кадром один и тот же.
struct Stage {
    passes: Passes,
    store: MachineStore,
    canvases: CanvasPool,
    picture: Texture,
    size: PixelSize,
    /// Точек картинки на точку проекта.
    scale: f64,
    frame: u64,
}

const FRAME: PixelSize = PixelSize {
    width: 320,
    height: 180,
};

impl Stage {
    fn new() -> Self {
        Self::shown(FRAME, 1.0)
    }

    fn shown(size: PixelSize, scale: f64) -> Self {
        let gpu = gpu();
        let points = (0..size.height).flat_map(|y| (0..size.width).map(move |x| (x, y)));
        let pixels: Vec<u8> = points
            .flat_map(|(x, y)| {
                let check = if (x / 20 + y / 20) % 2 == 0 { 60 } else { 110 };
                [check, (y * 255 / size.height / 2) as u8, 90, 255]
            })
            .collect();
        let stride = size.width as usize * 4;
        let picture = gpu
            .upload_texture(Purpose::Source, size.into(), Format::Rgba8, &pixels, stride)
            .unwrap();
        Self {
            passes: Passes::new(gpu, ShaderOrigin::Embedded, RenderPace::Offline),
            store: MachineStore::default(),
            canvases: CanvasPool::default(),
            picture,
            size,
            scale,
            frame: 0,
        }
    }

    /// Один кадр, где инструмент лежит столько раз, сколько дано историй.
    fn frame(&mut self, stories: &[Story]) -> (Vec<u8>, Vec<EngineError>) {
        self.frame += 1;
        self.store.begin_frame(self.frame);
        let gpu = self.passes.gpu().clone();
        let mut graph = Graph::default();
        let picture = Picture::on_screen(graph.external(&self.picture));
        let mut chain = Chain::over(picture, self.size);
        let list = stories.iter().map(|story| {
            MaskedEffect::from(VideoEffect::Catalog {
                settings: story.step(story.done.saturating_sub(1)).settings,
                cost: EffectCost::BUILT_IN,
                head_start: MediaTime::ZERO,
                past: Some(Past(Arc::new(story.clone()))),
            })
        });
        let list: Vec<_> = list.collect();
        let project = [self.size.width, self.size.height].map(|side| f64::from(side) / self.scale);
        let mut tools = effects::Tools {
            passes: &mut self.passes,
            luts: &mut LutCache::default(),
            masks: &mut MaskCache::default(),
            machines: &mut self.store,
            frame: self.frame,
            graph: &mut graph,
        };
        let ground = effects::Ground {
            pixels_per_unit: self.scale,
            sides: project,
            space: MaskSpace::whole_frame(self.size),
            objects: Objects::default(),
        };
        effects::apply(&mut chain, &mut tools, &list, &ground).unwrap();
        let (result, failures) = chain.finish(&mut self.passes, &mut graph).unwrap();
        let screen = gpu
            .create_texture(Purpose::Picture, self.size.into(), Format::Rgba8)
            .unwrap();
        let request = PassRequest {
            label: "To screen",
            shader: Shader::Screen,
            target: graph.external(&screen),
            load: Load::Clear(TRANSPARENT),
            first: result,
            second: None,
            slots: &EMPTY_SLOTS,
        };
        self.passes.add(&mut graph, request).unwrap();
        graph.run(&gpu, &mut self.canvases, |_| {}).unwrap();
        (read_texture(&screen).tight(), failures)
    }

    fn drawn(&mut self, story: &Story) -> Vec<u8> {
        let (pixels, failures) = self.frame(std::slice::from_ref(story));
        assert!(failures.is_empty(), "{failures:?}");
        pixels
    }

    fn refused(&mut self, story: &Story) -> String {
        let (pixels, failures) = self.frame(std::slice::from_ref(story));
        let untouched = self.frame(&[]).0;
        assert_eq!(pixels, untouched, "картинка под негодным инструментом цела");
        failures.iter().map(ToString::to_string).collect()
    }
}

fn point(pixels: &[u8], size: PixelSize, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * size.width + x) * 4) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

/// Показать кадр глазам: `FASTICREATOR_LOOK=<папка>`.
fn look(name: &str, pixels: &[u8], size: PixelSize) {
    if let Ok(folder) = std::env::var("FASTICREATOR_LOOK") {
        let mut file = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
        file.extend(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|point| &point[..3]),
        );
        std::fs::write(Path::new(&folder).join(format!("{name}.ppm")), file).unwrap();
    }
}

fn gap(one: &[u8], other: &[u8]) -> usize {
    one.iter()
        .zip(other)
        .filter(|(a, b)| a.abs_diff(**b) > 12)
        .count()
}

/// Снег, флаг и дым собраны одними папками: каждый виден, движется и слушается ветра.
#[test]
fn snow_a_flag_and_smoke_come_from_plain_folders() {
    let size = PixelSize {
        width: 640,
        height: 360,
    };
    let mut stage = Stage::shown(size, 1.0 / 3.0);
    let untouched = stage.frame(&[]).0;
    for name in ["falling-snow", "flying-flag", "drifting-smoke"] {
        let settings = sample(name);
        let pace = settings.effect().machine().unwrap().steps_per_second();
        let story = Story::still(&settings, 1);
        let mut frames = Vec::new();
        for second in [1, 3] {
            let pixels = stage.drawn(&story.at(second * pace));
            look(&format!("{name}-{second}"), &pixels, size);
            assert!(gap(&pixels, &untouched) > 4000, "{name}: виден");
            frames.push(pixels);
        }
        assert!(gap(&frames[0], &frames[1]) > 2000, "{name}: движется");
        let windy = Story {
            owner: 2,
            wind: [0.6, 0.0],
            ..story.at(3 * pace)
        };
        let blown = stage.drawn(&windy);
        look(&format!("{name}-wind"), &blown, size);
        assert!(
            gap(&frames[1], &blown) > 2000,
            "{name}: ветер монтажа его сносит"
        );
    }
}

/// Одно и то же место выглядит одинаково, как бы до него ни дошли: по кадрам, прыжком, из будущего.
#[test]
fn a_moment_looks_the_same_however_it_is_reached() {
    for name in ["falling-snow", "drifting-smoke", "flying-flag"] {
        let mut settings = with(&sample(name), "already", 0.0);
        if name == "drifting-smoke" {
            settings = with(&settings, "detail", 48.0);
        }
        let story = Story::still(&settings, 1);
        let mut walked = Stage::new();
        let mut last = Vec::new();
        for done in 1..=90 {
            last = walked.drawn(&story.at(done));
        }
        assert_eq!(
            walked.store.worked, 90,
            "{name}: каждый шаг сделан один раз"
        );
        let mut jumped = Stage::new();
        assert!(jumped.drawn(&story.at(90)) == last, "{name}: прыжок");
        jumped.drawn(&story.at(150));
        let before = jumped.store.worked;
        assert!(jumped.drawn(&story.at(90)) == last, "{name}: возврат");
        let again = jumped.store.worked - before;
        assert!(again <= 30, "{name}: от снимка, а не с начала: {again}");
    }
}

/// Считает шаги: каждый прибавляет единицу, и точка показывает, сколько их было.
fn counter() -> Settings {
    let knob = "[[knob]]\nid = \"adds\"\nname = \"A\"\nabout = \"T\"\ntype = \"float\"\ndefault = 1\nslider = [0, 9]\n";
    let rest = format!(
        "{knob}[[memory]]\nid = \"sum\"\nof = \"f32\"\nrows = 8\nturns = true\n\
         [[memory]]\nid = \"hits\"\nof = \"atomic<u32>\"\ncount = 2\n\
         [[step]]\nshader = \"add.wgsl\"\nover = \"sum\"\nrepeat = 2\nturn = [\"sum\"]\n\
         [[pass]]\nshader = \"show.wgsl\"\n"
    );
    let add = "struct Params { adds: f32 }
fn advance(cell: vec2u, now: Now, p: Params) {
    let own = sum_place(cell);
    // Второй повтор читает то, что записал первый.
    sum[own] = sum_before[own] + select(0.0, p.adds, now.turn == 1u);
    if now.turn == 0u { atomicAdd(&hits[1], 1u); }
}";
    let show = "fn pixel(color: Screen, at: Place, now: Now) -> Screen {
    return vec4f(sum_look(at.uv) / 255.0, f32(hits[1]) / f32(sum_size.x * sum_size.y) / 255.0, f32(now.number) / 255.0, 1.0);
}";
    Settings::new(effect(&rest, &[("add.wgsl", add), ("show.wgsl", show)]))
}

#[test]
fn steps_and_repeats_run_exactly_as_described() {
    let mut stage = Stage::new();
    let story = Story::still(&counter(), 1);
    for done in [1, 2, 70, 61, 200, 12] {
        let pixels = stage.drawn(&story.at(done));
        let expected = [done as u8, done as u8, (done - 1) as u8, 255];
        assert_eq!(point(&pixels, FRAME, 100, 90), expected, "шаг {done}");
    }
    // Один и тот же эффект виден в кадре дважды, в разные моменты: последним лежит второй.
    let (pixels, _) = stage.frame(&[story.at(40), story.at(33)]);
    assert_eq!(point(&pixels, FRAME, 9, 9)[0], 33);
    let (pixels, _) = stage.frame(&[story.at(41), story.at(34)]);
    assert_eq!(point(&pixels, FRAME, 9, 9)[0], 34);
}

/// Правка дальнего ключа не заставляет считать начало заново, а правка ближнего прежним снимкам не верит.
#[test]
fn an_edit_recounts_only_what_comes_after_it() {
    let mut stage = Stage::new();
    let one = counter();
    let late = |adds| Story {
        then: with(&one, "adds", adds),
        turns_at: 150,
        ..Story::still(&one, 180)
    };
    assert_eq!(point(&stage.drawn(&late(2.0)), FRAME, 5, 5)[0], 210);
    let before = stage.store.worked;
    assert_eq!(point(&stage.drawn(&late(0.0)), FRAME, 5, 5)[0], 150);
    assert_eq!(stage.store.worked - before, 60, "от снимка на 120-м шаге");
    let early = Story {
        first: with(&one, "adds", 0.0),
        turns_at: 30,
        ..Story::still(&one, 100)
    };
    assert_eq!(point(&stage.drawn(&early), FRAME, 5, 5)[0], 70);
}

/// Мелкий просмотр и полный экспорт считают одно и то же: сетка держится за проект, а не за точки экрана.
#[test]
fn the_calculation_does_not_know_how_big_it_is_shown() {
    let settings = with(&sample("drifting-smoke"), "already", 0.0);
    let story = Story::still(&settings, 60);
    let small = PixelSize {
        width: 160,
        height: 90,
    };
    let full = PixelSize {
        width: 640,
        height: 360,
    };
    let middle = |size: PixelSize, scale| {
        let mut stage = Stage::shown(size, scale);
        let pixels = stage.drawn(&story);
        let own = |x, y| {
            let [red, ..] = point(&pixels, size, size.width * x / 16, size.height * y / 9);
            red
        };
        [own(8, 7), own(8, 6), own(7, 7)]
    };
    let (few, many) = (middle(small, 0.25), middle(full, 1.0));
    for (few, many) in few.into_iter().zip(many) {
        assert!(few.abs_diff(many) < 14, "{few} {many}");
    }
}

/// Чужой код пробует повесить видеокарту и испортить чужую память: ничего не выходит.
#[test]
fn hostile_steps_are_harmless() {
    let own = |code: &str| {
        let rest = "[[memory]]\nid = \"dots\"\nof = \"f32\"\ncount = 4000\n\
                    [[step]]\nshader = \"step.wgsl\"\nover = \"dots\"\n\
                    [[pass]]\nshader = \"show.wgsl\"\n";
        let show = "fn pixel(color: Screen, at: Place) -> Screen { return vec4f(dots[u32(at.uv.x * 4000.0)], 0.0, 0.0, 1.0); }";
        Settings::new(effect(rest, &[("step.wgsl", code), ("show.wgsl", show)]))
    };
    let mut stage = Stage::new();
    let endless = own("fn advance(i: u32) { loop { dots[i] += 0.0; } dots[i] = 1.0; }");
    let pixels = stage.drawn(&Story::still(&endless, 2));
    assert_eq!(
        point(&pixels, FRAME, 50, 50)[0],
        255,
        "после цикла работа продолжилась"
    );
    let outside = own("fn advance(i: u32) { dots[i + 4000000u] = 1.0; dots[i] = 0.5; }");
    let pixels = stage.drawn(&Story::still(&outside, 1));
    assert!(point(&pixels, FRAME, 50, 50)[0].abs_diff(128) < 3);
}

#[test]
fn a_wrong_tool_says_what_is_wrong_and_harms_nothing() {
    let own = |memory: &str, code: &str| {
        let rest = format!(
            "{memory}[[memory]]\nid = \"dots\"\nof = \"f32\"\ncount = 40\n\
             [[step]]\nshader = \"step.wgsl\"\nover = \"dots\"\n"
        );
        Settings::new(effect(&rest, &[("step.wgsl", code)]))
    };
    let fine = "fn advance(i: u32) { dots[i] = 1.0; }";
    let mut stage = Stage::new();
    for (settings, expected) in [
        (own("", "fn other() {}"), "no main function `advance`"),
        (own("", "fn advance(i: vec3f) {}"), "cannot take vec3f"),
        (
            own("", "fn advance(i: u32) {\n  dots[i] = true;\n}"),
            "step.wgsl",
        ),
        (
            own(
                "",
                "struct Params { gain: f32 } fn advance(i: u32, p: Params) { dots[i] = p.gain; }",
            ),
            "no such knob",
        ),
        (
            own("", "fn advance(i: u32) { loops_left = 9; }"),
            "reserved",
        ),
        (
            own("[[memory]]\nid = \"idle\"\nof = \"f32\"\ncount = 4\n", fine),
            "no step ever touches the memory `idle`",
        ),
        (
            own(
                "[[memory]]\nid = \"huge\"\nof = \"Big\"\ncount = 1000000\nturns = true\n",
                "struct Big { all: array<vec4f, 40> } fn advance(i: u32) { dots[i] = huge[i].all[0].x; }",
            ),
            "the limit is 512 MB",
        ),
    ] {
        let found = stage.refused(&Story::still(&settings, 1));
        assert!(found.contains(expected), "{expected}: {found}");
    }
}

/// Проба меряет и шаги, а ошибку показывает в строке автора.
#[test]
fn the_trial_knows_the_price_of_a_step() {
    let gpu = gpu();
    let snow = sample("falling-snow");
    let cost = try_out(&gpu, snow.effect()).unwrap();
    // Заход по сетке стоит копейки. Дорогой запуск маленького соседнего шага не должен резать его на крошки: разгон
    // дыма тогда шёл бы полминуты. С чужой ценой порция падает до 1–3 тысяч мест на программной видеокарте и до 16 тысяч
    // на Radeon 780M, а со своей даже на слабой машине держится около ста тысяч.
    for name in ["falling-snow", "flying-flag", "drifting-smoke"] {
        let own = sample(name);
        let cost = try_out(&gpu, own.effect()).unwrap();
        let steps = own.effect().machine().unwrap().steps().len();
        let largest = (0..steps).map(|step| cost.items_at_once(step, 0.0)).max();
        assert!(largest > Some(20_000), "{name}: {largest:?}");
    }
    let plain = EffectCost::BUILT_IN.frame_time(FRAME);
    assert!(cost.frame_time(FRAME) > plain);

    let rest = "[[memory]]\nid = \"dots\"\nof = \"f32\"\ncount = 40\n\
                [[step]]\nshader = \"step.wgsl\"\nover = \"dots\"\n";
    let broken = effect(
        rest,
        &[("step.wgsl", "fn advance(i: u32) {\n  dots[i] = true;\n}")],
    );
    let Err(TrialFailure::Unfit { file, line, .. }) = try_out(&gpu, &broken) else {
        panic!("негодный шаг пробу не проходит");
    };
    assert_eq!((file.as_str(), line), ("probe/step.wgsl", Some(2)));
}
