//! Путь целиком на настоящем Vulkan со строгой проверкой: загрузка, рисование, чтение.
//! По умолчанию берётся видеокарта компьютера; другой драйвер задаёт `VK_DRIVER_FILES`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const WAIT: Duration = Duration::from_secs(20);

/// Видеокарта теста. При уничтожении проверяет, что нарушений Vulkan не было.
struct Strict(Gpu);

impl std::ops::Deref for Strict {
    type Target = Gpu;
    fn deref(&self) -> &Gpu {
        &self.0
    }
}

impl Drop for Strict {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.0.wait_idle(WAIT).unwrap();
            assert_eq!(self.0.complaints(), Vec::<String>::new());
        }
    }
}

fn open() -> Strict {
    Strict(
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки"),
    )
}

/// Красит цель текстурой, умноженной на параметр.
const PAINT: &str = "
struct Params { factor: vec4f }
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
var<immediate> params: Params;
struct Fragment { @builtin(position) position: vec4f, @location(0) uv: vec2f }
@vertex fn corner(@builtin(vertex_index) index: u32) -> Fragment {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Fragment(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}
@fragment fn paint(input: Fragment) -> @location(0) vec4f {
    return textureSampleLevel(picture, reading, input.uv, 0.0) * params.factor;
}";

fn paint(gpu: &Gpu, blend: Blend) -> Pipeline {
    gpu.create_pipeline(&PipelineSpec {
        label: "покраска",
        wgsl: PAINT,
        vertex_entry: "corner",
        fragment_entry: "paint",
        vertices: None,
        topology: Topology::Triangles,
        blend,
        target: Format::Rgba8,
    })
    .unwrap()
}

fn bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_ne_bytes())
        .collect()
}

/// Четыре точки: красная, зелёная, синяя, белая. В строках источника есть лишний хвост.
fn quadrants(gpu: &Gpu) -> Texture {
    let rows = [
        255, 0, 0, 255, 0, 255, 0, 255, 9, 9, 9, 9, //
        0, 0, 255, 255, 255, 255, 255, 255,
    ];
    gpu.upload_texture(Purpose::Source, Size::new(2, 2), Format::Rgba8, &rows, 12)
        .unwrap()
}

#[test]
fn picture_keeps_its_orientation_and_colors_on_the_way_through_the_shader() {
    let gpu = open();
    let source = quadrants(&gpu);
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(4, 4), Format::Rgba8)
        .unwrap();
    let pipeline = paint(&gpu, Blend::Replace);
    let nearest = Sampler {
        magnify: Filter::Nearest,
        ..Sampler::LINEAR
    };
    let mut recorder = gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear([0.0; 4]), &[&source]);
    pass.set_pipeline(&pipeline);
    pass.bind(&[&source], nearest).unwrap();
    pass.set_parameters(&bytes(&[1.0; 4])).unwrap();
    pass.draw(3);
    drop(pass);
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&target).unwrap().bytes;
    let at = |x: usize, y: usize| <[u8; 4]>::try_from(&pixels[(y * 4 + x) * 4..][..4]).unwrap();
    assert_eq!(at(0, 0), [255, 0, 0, 255]);
    assert_eq!(at(3, 0), [0, 255, 0, 255]);
    assert_eq!(at(0, 3), [0, 0, 255, 255]);
    assert_eq!(at(3, 3), [255, 255, 255, 255]);
}

#[test]
fn passes_of_one_recording_see_each_other_and_blend() {
    let gpu = open();
    let size = Size::new(8, 8);
    let white = gpu
        .upload_texture(
            Purpose::Source,
            Size::new(1, 1),
            Format::Rgba8,
            &[255; 4],
            4,
        )
        .unwrap();
    let first = gpu
        .create_texture(Purpose::Canvas, size, Format::Rgba8)
        .unwrap();
    let second = gpu
        .create_texture(Purpose::Canvas, size, Format::Rgba8)
        .unwrap();
    let replace = paint(&gpu, Blend::Replace);
    let over = paint(&gpu, Blend::Over);
    let mut recorder = gpu.recorder().unwrap();
    recorder.clear(&second, RED);
    for (target, source, pipeline, load) in [
        // Полупрозрачная серая заготовка, затем она же поверх красного холста дважды.
        (&first, &white, &replace, Load::Clear([0.0; 4])),
        (&second, &first, &over, Load::Keep),
        (&second, &first, &over, Load::Keep),
    ] {
        let factor = if target == &first { 0.5 } else { 1.0 };
        let mut pass = recorder.pass(target, load, &[source]);
        pass.set_pipeline(pipeline);
        pass.bind(&[source], Sampler::LINEAR).unwrap();
        pass.set_parameters(&bytes(&[factor; 4])).unwrap();
        pass.draw(3);
    }
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&second).unwrap().bytes;
    // Красный: 1 → 0.5 + 0.5 = 1. Зелёный: 0 → 0.5 → 0.75.
    let [red, green, _, alpha] = pixels[..4] else {
        panic!("мало пикселей")
    };
    assert_eq!((red, alpha), (255, 255));
    assert!(green.abs_diff(191) <= 2, "{green}");
}

#[test]
fn part_of_a_texture_is_replaced_and_the_rest_stays() {
    let gpu = open();
    let texture = quadrants(&gpu);
    let mut recorder = gpu.recorder().unwrap();
    let corner = Region {
        x: 1,
        y: 1,
        size: Size::new(1, 1),
    };
    recorder.upload(&texture, corner, &[7; 4], 4).unwrap();
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&texture).unwrap().bytes;
    assert_eq!(pixels[..4], [255, 0, 0, 255]);
    assert_eq!(pixels[12..], [7; 4]);
}

#[test]
fn geometry_is_drawn_inside_the_scissor_only() {
    let gpu = open();
    const SHADER: &str = "
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
@vertex fn place(@location(0) position: vec2f, @location(1) unused: u32) -> @builtin(position) vec4f {
    return vec4f(position, 0.0, 1.0);
}
@fragment fn fill() -> @location(0) vec4f {
    return textureSampleLevel(picture, reading, vec2f(0.5), 0.0);
}";
    let pipeline = gpu
        .create_pipeline(&PipelineSpec {
            label: "вершины",
            wgsl: SHADER,
            vertex_entry: "place",
            fragment_entry: "fill",
            vertices: Some(VertexLayout {
                stride: 12,
                attributes: &[
                    VertexAttribute {
                        offset: 0,
                        format: VertexFormat::Float2,
                    },
                    VertexAttribute {
                        offset: 8,
                        format: VertexFormat::Uint,
                    },
                ],
            }),
            topology: Topology::Triangles,
            blend: Blend::Interface,
            target: Format::Rgba8,
        })
        .unwrap();
    let vertices = bytes(&[
        9.0, 9.0,
        0.0, // лишняя вершина: её пропускает смещение
        -1.0, -1.0, 0.0, 3.0, -1.0, 0.0, -1.0, 3.0, 0.0,
    ]);
    let indices: Vec<u8> = [0u32, 1, 2].iter().flat_map(|i| i.to_ne_bytes()).collect();
    let buffer = gpu.create_geometry(&[&vertices, &indices]).unwrap();
    let white = gpu
        .upload_texture(
            Purpose::Source,
            Size::new(1, 1),
            Format::Rgba8,
            &[255; 4],
            4,
        )
        .unwrap();
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(4, 1), Format::Rgba8)
        .unwrap();
    let mut recorder = gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear(RED), &[&white]);
    pass.set_pipeline(&pipeline);
    pass.bind(&[&white], Sampler::LINEAR).unwrap();
    pass.set_geometry(&buffer, vertices.len() as u64);
    // Ширина с запасом: лишнее отрезается краем цели.
    pass.set_scissor(Scissor {
        x: 2,
        y: 0,
        width: 100,
        height: 100,
    });
    pass.draw_indexed(0..3, 1);
    drop(pass);
    // Буфер и текстура уходят раньше, чем видеокарта начала работу.
    drop((buffer, white, pipeline));
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&target).unwrap().bytes;
    assert_eq!(pixels[4..8], [255, 0, 0, 255]);
    assert_eq!(pixels[8..], [255; 8]);
}

#[test]
fn kept_resource_lives_until_the_work_is_done() {
    struct Flag(Arc<AtomicBool>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let gpu = open();
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(4, 4), Format::Rgba8)
        .unwrap();
    let dropped = Arc::new(AtomicBool::new(false));
    let mut recorder = gpu.recorder().unwrap();
    recorder.clear(&target, RED);
    recorder.keep(Flag(dropped.clone()));
    assert!(!dropped.load(Ordering::SeqCst));
    let submission = recorder.submit().unwrap();
    gpu.wait(submission, WAIT).unwrap();
    assert!(dropped.load(Ordering::SeqCst));

    // Брошенная запись отпускает ресурсы сразу, а видеокарта остаётся рабочей.
    let dropped = Arc::new(AtomicBool::new(false));
    let mut abandoned = gpu.recorder().unwrap();
    abandoned.clear(&target, [0.0; 4]);
    abandoned.keep(Flag(dropped.clone()));
    drop(abandoned);
    assert!(dropped.load(Ordering::SeqCst));
    assert_eq!(
        gpu.read_texture(&target).unwrap().bytes[..4],
        [255, 0, 0, 255]
    );
}

#[test]
fn threads_share_one_gpu() {
    let gpu = open();
    std::thread::scope(|scope| {
        for number in 0u8..4 {
            let gpu = &gpu;
            scope.spawn(move || {
                for _ in 0..25 {
                    let level = f32::from(number) / 4.0;
                    let target = gpu
                        .create_texture(Purpose::Canvas, Size::new(16, 16), Format::Rgba16Float)
                        .unwrap();
                    let shown = gpu
                        .create_texture(Purpose::Canvas, Size::new(16, 16), Format::Rgba8)
                        .unwrap();
                    let mut recorder = gpu.recorder().unwrap();
                    recorder.clear(&target, [level; 4]);
                    recorder.clear(&shown, [level; 4]);
                    recorder.submit().unwrap();
                    let pixels = gpu.read_texture(&shown).unwrap().bytes;
                    assert!(pixels[0].abs_diff((level * 255.0).round() as u8) <= 1);
                }
            });
        }
    });
}

#[test]
fn mistakes_are_reported_and_do_not_reach_the_gpu() {
    let gpu = open();
    let broken = gpu.create_pipeline(&PipelineSpec {
        label: "сломанный",
        wgsl: "fn oops( {",
        vertex_entry: "a",
        fragment_entry: "b",
        vertices: None,
        topology: Topology::Triangles,
        blend: Blend::Replace,
        target: Format::Rgba8,
    });
    assert!(matches!(broken, Err(GpuError::Shader { label, .. }) if label == "сломанный"));
    let short = gpu.upload_texture(
        Purpose::Source,
        Size::new(4, 4),
        Format::Rgba8,
        &[0; 60],
        16,
    );
    assert!(matches!(short, Err(GpuError::Failed { .. })));

    let texture = quadrants(&gpu);
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(2, 2), Format::Rgba8)
        .unwrap();
    let pipeline = paint(&gpu, Blend::Replace);
    let mut recorder = gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear(RED), &[]);
    assert!(
        pass.bind(&[&texture], Sampler::LINEAR).is_err(),
        "нет конвейера"
    );
    pass.set_pipeline(&pipeline);
    assert!(pass.bind(&[], Sampler::LINEAR).is_err(), "мало текстур");
    assert!(
        pass.bind(&[&texture], Sampler::LINEAR).is_err(),
        "текстура не среди входов"
    );
    assert!(pass.set_parameters(&[0; 4]).is_err(), "мало параметров");
    drop(pass);
    recorder.submit().unwrap();
    assert_eq!(
        gpu.read_texture(&target).unwrap().bytes[..4],
        [255, 0, 0, 255]
    );
}

/// Параметров может быть больше, чем влезает в команду, а картинку можно передать в функцию:
/// на этом держится склейка эффектов.
#[test]
fn large_parameters_travel_in_a_buffer_and_textures_reach_functions() {
    let gpu = open();
    let shader = "
struct Curve { points: array<vec4f, 16>, strength: f32 }
struct Params { offset: vec2f, curve: Curve, last: vec4f }
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
@group(0) @binding(2) var<storage, read> params: Params;
@vertex fn corner(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(f32((index << 1u) & 2u) * 2.0 - 1.0, 1.0 - f32(index & 2u) * 2.0, 0.0, 1.0);
}
fn look(source: texture_2d<f32>, curve: Curve) -> vec4f {
    return textureSampleLevel(source, reading, params.offset, 0.0) * curve.strength + curve.points[15];
}
@fragment fn paint() -> @location(0) vec4f { return look(picture, params.curve) + params.last; }";
    let pipeline = gpu
        .create_pipeline(&PipelineSpec {
            label: "буфер параметров",
            wgsl: shader,
            vertex_entry: "corner",
            fragment_entry: "paint",
            vertices: None,
            topology: Topology::Triangles,
            blend: Blend::Replace,
            target: Format::Rgba8,
        })
        .unwrap();
    let interface = pipeline.interface();
    assert_eq!(
        (interface.source, interface.parameter_bytes),
        (ParameterSource::Buffer, 304)
    );
    let fields: Vec<_> = interface
        .parameters
        .iter()
        .map(|field| (field.name.as_str(), field.offset, field.kind))
        .collect();
    assert_eq!(
        fields,
        [
            ("offset", 0, ParameterKind::Float(2)),
            ("curve.points", 16, ParameterKind::Composite),
            ("curve.strength", 272, ParameterKind::Float(1)),
            ("last", 288, ParameterKind::Float(4)),
        ]
    );
    let mut values = [0.0f32; 76];
    values[..2].copy_from_slice(&[0.25, 0.25]); // красная четверть
    values[4 + 15 * 4 + 1] = 0.4; // последняя точка кривой: зелёный
    values[68] = 0.5; // сила
    values[74] = 0.2; // синий из последнего поля
    let source = quadrants(&gpu);
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(2, 2), Format::Rgba8)
        .unwrap();
    let mut recorder = gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear(RED), &[&source]);
    pass.set_pipeline(&pipeline);
    pass.bind(&[&source], Sampler::LINEAR).unwrap();
    assert!(pass.set_parameters(&[0; 300]).is_err());
    pass.set_parameters(&bytes(&values)).unwrap();
    pass.draw(3);
    drop(pass);
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&target).unwrap().bytes;
    let [red, green, blue, _] = pixels[..4] else {
        panic!("мало пикселей")
    };
    for (channel, expected) in [(red, 128), (green, 102), (blue, 51)] {
        assert!(channel.abs_diff(expected) <= 2, "{:?}", &pixels[..4]);
    }
}

/// Рисует столбики, по одному на число списка. Длина списка заранее не известна.
const COLUMNS: &str = "
struct Columns { height: vec4f, list: array<vec4f> }
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
@group(0) @binding(2) var<storage, read> columns: Columns;
struct Fragment { @builtin(position) position: vec4f, @location(0) @interpolate(flat) level: f32 }
@vertex fn corner(@builtin(vertex_index) vertex: u32) -> Fragment {
    let column = columns.list[vertex / 6u];
    var corners = array(vec2f(0.0), vec2f(1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, 1.0), vec2f(1.0, 0.0), vec2f(1.0));
    let corner = corners[vertex % 6u];
    let x = mix(column.x, column.y, corner.x);
    return Fragment(vec4f(x, corner.y * 2.0 - 1.0, 0.0, 1.0), column.z * columns.height.x);
}
@fragment fn paint(input: Fragment) -> @location(0) vec4f {
    return textureSampleLevel(picture, reading, vec2f(0.5), 0.0) * input.level;
}";

/// Список любой длины доходит до вершин, а наложенные фигуры не складываются: остаётся
/// самое большое.
#[test]
fn a_list_of_any_length_is_drawn_and_united_shapes_do_not_add_up() {
    let gpu = open();
    let pipeline = gpu
        .create_pipeline(&PipelineSpec {
            label: "столбики",
            wgsl: COLUMNS,
            vertex_entry: "corner",
            fragment_entry: "paint",
            vertices: None,
            topology: Topology::Triangles,
            blend: Blend::Union,
            target: Format::Rgba8,
        })
        .unwrap();
    let target = gpu
        .create_texture(Purpose::Canvas, Size::new(8, 1), Format::Rgba8)
        .unwrap();
    // Левая половина, правая половина и середина поверх обеих.
    let columns: [[f32; 4]; 3] = [
        [-1.0, 0.0, 0.2, 0.0],
        [0.0, 1.0, 0.8, 0.0],
        [-0.5, 0.5, 0.4, 0.0],
    ];
    let mut parameters = bytes(&[1.0, 0.0, 0.0, 0.0]);
    for column in &columns {
        parameters.extend(bytes(column));
    }
    let white = gpu
        .upload_texture(
            Purpose::Source,
            Size::new(1, 1),
            Format::Rgba8,
            &[255; 4],
            4,
        )
        .unwrap();
    let mut recorder = gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear([0.0; 4]), &[&white]);
    pass.set_pipeline(&pipeline);
    pass.bind(&[&white], Sampler::LINEAR).unwrap();
    // Обрезанный посреди числа список не принимается.
    assert!(pass.set_parameters(&parameters[..40]).is_err());
    pass.set_parameters(&parameters).unwrap();
    pass.draw(18);
    drop(pass);
    recorder.submit().unwrap();
    let pixels = gpu.read_texture(&target).unwrap().bytes;
    let reds: Vec<u8> = pixels.chunks(4).take(8).map(|pixel| pixel[0]).collect();
    assert_eq!(reds, [51, 51, 102, 102, 204, 204, 204, 204]);
}
