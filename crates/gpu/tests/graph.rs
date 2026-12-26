//! Граф кадра, профайлер, учёт памяти и замена шейдеров на настоящем Vulkan.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

const SIZE: Size = Size::new(64, 64);
const WAIT: Duration = Duration::from_secs(20);

/// Прибавляет к картинке `step`: по итогу видно, сколько проходов выполнено.
const ADD: EmbeddedShader = EmbeddedShader {
    file: "add.wgsl",
    text: "
struct Params { color: vec3f, step: f32 }
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
var<immediate> params: Params;
struct Fragment { @builtin(position) position: vec4f, @location(0) uv: vec2f }
@vertex fn corner(@builtin(vertex_index) index: u32) -> Fragment {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Fragment(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment fn add(input: Fragment) -> @location(0) vec4f {
    let before = textureSampleLevel(picture, reading, input.uv, 0.0);
    return vec4f(before.rgb + params.color * params.step, 1.0);
}",
};

fn open() -> Gpu {
    Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки")
}

fn pipeline(gpu: &Gpu, text: &str) -> Result<Pipeline> {
    gpu.create_pipeline(&PipelineSpec {
        label: "прибавка",
        wgsl: text,
        vertex_entry: "corner",
        fragment_entry: "add",
        vertices: None,
        topology: Topology::Triangles,
        blend: Blend::Replace,
        target: Format::Rgba8,
    })
}

fn add(pipeline: &Pipeline, label: &str, from: Image, target: Image) -> Draw {
    Draw {
        label: label.into(),
        pipeline: pipeline.clone(),
        target,
        load: Load::Clear([0.0; 4]),
        inputs: vec![from],
        sampler: Sampler::LINEAR,
        parameters: [1.0f32, 1.0, 1.0, 0.1]
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect(),
        vertices: 3,
        copies: Draw::ONCE,
        buffers: Vec::new(),
        bands: Draw::WHOLE,
    }
}

fn black(gpu: &Gpu) -> Texture {
    gpu.upload_texture(
        Purpose::Source,
        Size::new(1, 1),
        Format::Rgba8,
        &[0, 0, 0, 255],
        4,
    )
    .unwrap()
}

/// Цепочка из `length` проходов и один лишний, который никто не читает.
fn chain(gpu: &Gpu, pipeline: &Pipeline, length: usize) -> (Graph, Texture) {
    let mut graph = Graph::default();
    let mut current = graph.external(&black(gpu));
    for number in 1..length {
        let next = graph.canvas(SIZE, Format::Rgba8);
        graph.draw(add(pipeline, &format!("проход {number}"), current, next));
        current = next;
    }
    let unused = graph.canvas(SIZE, Format::Rgba8);
    graph.draw(add(pipeline, "лишний", current, unused));
    let shown = gpu
        .create_texture(Purpose::Picture, SIZE, Format::Rgba8)
        .unwrap();
    let target = graph.external(&shown);
    graph.draw(add(pipeline, "последний", current, target));
    (graph, shown)
}

#[test]
fn long_chain_needs_two_canvases_and_skips_what_nobody_reads() {
    let gpu = open();
    let pipeline = pipeline(&gpu, ADD.text).unwrap();
    let mut pool = CanvasPool::default();
    let mut memory = Vec::new();
    for _ in 0..3 {
        let (graph, shown) = chain(&gpu, &pipeline, 8);
        let report = graph.run(&gpu, &mut pool, |_| {}).unwrap();
        assert_eq!((report.executed, report.skipped), (8, 1));
        assert_eq!((report.canvases, report.textures), (7, 2));
        let level = gpu.read_texture(&shown).unwrap().bytes[0];
        assert!(level.abs_diff(204) <= 4, "восемь шагов по 0.1: {level}");
        memory.push(gpu.memory().used(Purpose::Canvas));
    }
    assert!(memory[0] > 0);
    assert_eq!(
        memory[0], memory[2],
        "следующие кадры берут память из запаса"
    );
    pool.clear();
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.memory().used(Purpose::Canvas), 0);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn work_that_will_be_wiped_is_skipped_and_drawing_over_is_kept() {
    let gpu = open();
    let pipeline = pipeline(&gpu, ADD.text).unwrap();
    let shown = gpu
        .create_texture(Purpose::Picture, SIZE, Format::Rgba8)
        .unwrap();
    let mut graph = Graph::default();
    let source = graph.external(&black(&gpu));
    let canvas = graph.canvas(SIZE, Format::Rgba8);
    graph.clear(canvas, [1.0; 4]); // сотрёт следующий проход
    graph.draw(add(&pipeline, "основа", source, canvas));
    let target = graph.external(&shown);
    graph.draw(add(&pipeline, "итог", canvas, target));
    let mut pool = CanvasPool::default();
    let report = graph.run(&gpu, &mut pool, |_| {}).unwrap();
    assert_eq!((report.executed, report.skipped), (2, 1));
    let level = gpu.read_texture(&shown).unwrap().bytes[0];
    assert!(level.abs_diff(51) <= 2, "{level}");

    // Рисовать поверх неочищенного холста нельзя: там чужая старая картинка.
    let mut graph = Graph::default();
    let source = graph.external(&black(&gpu));
    let canvas = graph.canvas(SIZE, Format::Rgba8);
    graph.draw(Draw {
        load: Load::Keep,
        ..add(&pipeline, "поверх", source, canvas)
    });
    let target = graph.external(&shown);
    graph.draw(add(&pipeline, "итог", canvas, target));
    assert!(graph.run(&gpu, &mut pool, |_| {}).is_err());
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Полосы закрывают холст ровно один раз, а соседние проходы остаются целыми.
#[test]
fn a_long_pass_is_sent_in_bands_and_looks_the_same() {
    let gpu = open();
    let pipeline = pipeline(&gpu, ADD.text).unwrap();
    let mut pool = CanvasPool::default();
    let mut draw = |bands: u32| {
        let shown = gpu
            .create_texture(Purpose::Picture, SIZE, Format::Rgba8)
            .unwrap();
        let mut graph = Graph::default();
        let source = graph.external(&black(&gpu));
        let [first, long] = [(); 2].map(|()| graph.canvas(SIZE, Format::Rgba8));
        graph.draw(add(&pipeline, "до", source, first));
        graph.draw(Draw {
            bands: NonZeroU32::new(bands).unwrap(),
            ..add(&pipeline, "долгий", first, long)
        });
        let target = graph.external(&shown);
        graph.draw(add(&pipeline, "после", long, target));
        let report = graph.run(&gpu, &mut pool, |_| {}).unwrap();
        assert_eq!(report.executed, 3);
        (gpu.read_texture(&shown).unwrap().bytes, report.submissions)
    };
    let (whole, submissions) = draw(1);
    assert_eq!(submissions, 1);
    // Семь не делит высоту нацело, а тысяча больше самой высоты.
    for (bands, expected) in [(7, 7 + 2), (1000, SIZE.height + 2)] {
        let (picture, submissions) = draw(bands);
        assert!(picture == whole, "{bands}: полосы видны");
        assert_eq!(submissions, expected);
    }
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn profiler_names_every_pass_and_costs_nothing_when_off() {
    let gpu = open();
    let pipeline = pipeline(&gpu, ADD.text).unwrap();
    let mut pool = CanvasPool::default();
    let mut run = || {
        let (graph, _) = chain(&gpu, &pipeline, 3);
        graph.run(&gpu, &mut pool, |_| {}).unwrap();
        gpu.wait_idle(WAIT).unwrap();
        gpu.take_timings()
            .into_iter()
            .filter(|timing| !timing.spans.is_empty())
            .collect::<Vec<_>>()
    };
    assert!(run().is_empty());
    gpu.set_profiling(true);
    let timings = run();
    let labels: Vec<_> = timings[0].spans.iter().map(|span| &span.label).collect();
    assert_eq!(labels, ["проход 1", "проход 2", "последний"]);
    for span in &timings[0].spans {
        assert!((0.0..1000.0).contains(&span.milliseconds), "{span:?}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn parameters_are_described_by_the_shader_itself() {
    let gpu = open();
    let pipeline = pipeline(&gpu, ADD.text).unwrap();
    let interface = pipeline.interface();
    assert_eq!((interface.textures, interface.parameter_bytes), (1, 16));
    let fields: Vec<_> = interface
        .parameters
        .iter()
        .map(|field| (field.name.as_str(), field.offset, field.kind))
        .collect();
    assert_eq!(
        fields,
        [
            ("color", 0, ParameterKind::Float(3)),
            ("step", 12, ParameterKind::Float(1))
        ]
    );
    let gap = ADD.text.replace("@binding(1)", "@binding(5)");
    assert!(
        self::pipeline(&gpu, &gap).is_err(),
        "номера входов не подряд"
    );
}

#[test]
fn shader_file_is_replaced_on_the_fly() {
    let folder = std::env::temp_dir().join(format!("fasticreator-shaders-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(ADD.file);
    std::fs::write(&file, ADD.text).unwrap();
    let mut texts = ShaderTexts::new(ShaderOrigin::Folder(folder.clone()));
    let start = Instant::now();
    assert_eq!(texts.text(ADD), ADD.text);
    assert!(texts.take_changes(start).is_empty());
    std::fs::write(&file, "новый текст").unwrap();
    // Явное время: часы файловой системы могли не успеть сдвинуться.
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    let opened = std::fs::File::options().write(true).open(&file).unwrap();
    opened.set_modified(later).unwrap();
    assert!(
        texts.take_changes(start).is_empty(),
        "проверка не чаще срока"
    );
    assert_eq!(
        texts.take_changes(start + Duration::from_secs(1)),
        [ADD.file]
    );
    assert_eq!(texts.text(ADD), "новый текст");
    // Пропавший на миг файл не портит работающий шейдер.
    std::fs::remove_file(&file).unwrap();
    assert!(
        texts
            .take_changes(start + Duration::from_secs(2))
            .is_empty()
    );
    assert_eq!(texts.text(ADD), "новый текст");
    std::fs::remove_dir_all(&folder).unwrap();

    let mut embedded = ShaderTexts::new(ShaderOrigin::Embedded);
    assert_eq!(embedded.text(ADD), ADD.text);
    assert!(embedded.take_changes(start).is_empty());
}

#[test]
fn foreign_memory_counts_in_the_same_budget() {
    let gpu = open();
    let before = gpu.memory().total();
    let reservation = gpu.reserve(Purpose::Decoder, 1 << 20);
    assert_eq!(gpu.memory().used(Purpose::Decoder), 1 << 20);
    assert_eq!(gpu.memory().total(), before + (1 << 20));
    drop(reservation);
    assert_eq!(gpu.memory().total(), before);
}
