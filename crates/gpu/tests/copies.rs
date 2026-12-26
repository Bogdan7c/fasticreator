//! Много копий одной командой: их места шейдер считает сам или берёт из буфера, который заполнила
//! видеокарта. Процессор этих мест не видит.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::*;
use std::num::NonZeroU32;

/// Копия — одна точка холста, поэтому по картинке видно каждую.
const SIDE: u32 = 16;
const COPIES: u32 = SIDE * SIDE;

/// Кладёт копию с номером `n` в точку `places[n]` и красит её этим номером.
const DRAWING: &str = "
struct Params { side: f32, blue: f32 }
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
var<immediate> params: Params;
@group(0) @binding(2) var<storage, read> places: array<vec2f>;
struct Spot { @builtin(position) position: vec4f, @location(0) @interpolate(flat) number: u32 }
@vertex fn place(@builtin(vertex_index) corner: u32, @builtin(instance_index) copy: u32) -> Spot {
    let uv = (places[copy] + vec2f(f32(corner & 1u), f32(corner >> 1u))) / params.side;
    return Spot(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), copy);
}
@fragment fn paint(spot: Spot) -> @location(0) vec4f {
    return vec4f(f32(spot.number % 256u) / 255.0, 0.0, params.blue, 1.0);
}";

/// Ставит копии строками, начиная с последней.
const PLACING: &str = "
struct Params { side: u32, count: u32 }
var<immediate> params: Params;
@group(0) @binding(0) var<storage, read_write> places: array<vec2f>;
@compute @workgroup_size(64) fn place(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= params.count { return; }
    let from_end = params.count - 1u - id.x;
    places[id.x] = vec2f(f32(from_end % params.side), f32(from_end / params.side));
}";

struct Lab {
    gpu: Gpu,
    drawing: Pipeline,
    placing: ComputePipeline,
    pool: CanvasPool,
    screen: Texture,
}

impl Lab {
    fn open() -> Self {
        let gpu = Gpu::headless(Validation::Strict)
            .expect("для проверки нужны Vulkan 1.3 и слой проверки");
        let drawing = gpu
            .create_pipeline(&PipelineSpec {
                label: "копии",
                wgsl: DRAWING,
                vertex_entry: "place",
                fragment_entry: "paint",
                vertices: None,
                topology: Topology::TriangleStrip,
                blend: Blend::Replace,
                target: Format::Rgba8,
            })
            .unwrap();
        let placing = gpu
            .create_compute_pipeline(&ComputeSpec {
                label: "места",
                wgsl: PLACING,
                entry: "place",
            })
            .unwrap();
        let screen = gpu
            .create_texture(Purpose::Picture, Size::new(SIDE, SIDE), Format::Rgba8)
            .unwrap();
        Self {
            gpu,
            drawing,
            placing,
            pool: CanvasPool::default(),
            screen,
        }
    }

    fn places(&self) -> Buffer {
        let bytes = u64::from(COPIES) * 8;
        self.gpu.create_storage(Purpose::Table, bytes).unwrap()
    }

    fn placing(&self, places: &Buffer) -> Compute {
        Compute {
            label: "места".into(),
            pipeline: self.placing.clone(),
            inputs: Vec::new(),
            buffers: vec![places.clone()],
            parameters: [SIDE, COPIES]
                .iter()
                .flat_map(|n| n.to_ne_bytes())
                .collect(),
            groups: [COPIES.div_ceil(64), 1, 1],
        }
    }

    fn drawing(&self, graph: &mut Graph, buffers: Vec<Buffer>) -> Draw {
        let picture = self
            .gpu
            .upload_texture(Purpose::Source, Size::new(1, 1), Format::Rgba8, &[0; 4], 4)
            .unwrap();
        Draw {
            label: "копии".into(),
            pipeline: self.drawing.clone(),
            target: graph.external(&self.screen),
            load: Load::Clear([0.0; 4]),
            inputs: vec![graph.external(&picture)],
            sampler: Sampler::LINEAR,
            parameters: [SIDE as f32, 1.0]
                .iter()
                .flat_map(|n| n.to_ne_bytes())
                .collect(),
            vertices: 4,
            copies: NonZeroU32::new(COPIES).unwrap(),
            buffers,
            bands: Draw::WHOLE,
        }
    }

    fn run(&mut self, graph: Graph) -> Result<GraphReport> {
        graph.run(&self.gpu, &mut self.pool, |_| ())
    }

    fn assert_every_copy_is_in_its_place(&self) {
        let rows = self.gpu.read_texture(&self.screen).unwrap();
        let numbers: Vec<_> = rows.bytes.chunks(4).map(|dot| (dot[0], dot[2])).collect();
        let expected: Vec<_> = (0..COPIES)
            .rev()
            .map(|number| (number as u8, 255))
            .collect();
        assert_eq!(numbers, expected);
    }
}

#[test]
fn copies_are_drawn_where_the_computation_has_put_them() {
    let mut lab = Lab::open();
    let places = lab.places();
    // Второй кадр снова пишет в буфер, из которого мог ещё рисовать первый.
    for _ in 0..2 {
        let mut graph = Graph::default();
        graph.compute(lab.placing(&places));
        let draw = lab.drawing(&mut graph, vec![places.clone()]);
        graph.draw(draw);
        let report = lab.run(graph).unwrap();
        assert_eq!((report.executed, report.skipped), (2, 0));
    }
    lab.assert_every_copy_is_in_its_place();
    assert_eq!(lab.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn long_drawing_in_bands_reads_the_same_buffer() {
    let mut lab = Lab::open();
    let places = lab.places();
    let mut graph = Graph::default();
    graph.compute(lab.placing(&places));
    let mut draw = lab.drawing(&mut graph, vec![places]);
    draw.bands = NonZeroU32::new(4).unwrap();
    graph.draw(draw);
    assert!(lab.run(graph).unwrap().submissions > 4);
    lab.assert_every_copy_is_in_its_place();
    assert_eq!(lab.gpu.complaints(), Vec::<String>::new());
}

#[test]
fn computation_nobody_draws_from_is_skipped() {
    let mut lab = Lab::open();
    let (places, unused) = (lab.places(), lab.places());
    let mut graph = Graph::default();
    graph.compute(lab.placing(&unused));
    graph.compute(lab.placing(&places));
    let draw = lab.drawing(&mut graph, vec![places.clone()]);
    graph.draw(draw);
    // Этот буфер прочли раньше, чем он заполнен заново: заполнять его в этом кадре незачем.
    graph.compute(lab.placing(&places));
    let report = lab.run(graph).unwrap();
    assert_eq!((report.executed, report.skipped), (2, 2));
    lab.assert_every_copy_is_in_its_place();
}

#[test]
fn drawing_refuses_a_wrong_set_of_buffers() {
    let mut lab = Lab::open();
    for buffers in [Vec::new(), vec![lab.places(), lab.places()]] {
        let mut graph = Graph::default();
        let draw = lab.drawing(&mut graph, buffers);
        graph.draw(draw);
        let refusal = lab.run(graph).unwrap_err().to_string();
        assert!(refusal.contains("не то число буферов"), "{refusal}");
    }
    let places = lab.places();
    let picture = lab.screen.clone();
    let target = lab
        .gpu
        .create_texture(Purpose::Picture, Size::new(4, 4), Format::Rgba8)
        .unwrap();
    let mut recorder = lab.gpu.recorder().unwrap();
    let mut pass = recorder.pass(&target, Load::Clear([0.0; 4]), &[&picture]);
    pass.set_pipeline(&lab.drawing);
    let refusal = pass.bind_buffers(&[&places]).unwrap_err().to_string();
    assert!(refusal.contains("не подготовлен"), "{refusal}");
}

#[test]
fn shader_tells_parameters_from_plain_buffers() {
    let lab = Lab::open();
    let shape = |interface: &Interface| {
        (
            interface.source,
            interface.parameter_bytes,
            interface.buffers,
        )
    };
    assert_eq!(
        shape(lab.drawing.interface()),
        (ParameterSource::Command, 8, 1)
    );
    let build = |text: &str| {
        lab.gpu.create_pipeline(&PipelineSpec {
            label: "параметры в буфере",
            wgsl: text,
            vertex_entry: "place",
            fragment_entry: "paint",
            vertices: None,
            topology: Topology::TriangleStrip,
            blend: Blend::Replace,
            target: Format::Rgba8,
        })
    };
    // Параметры в буфере занимают первый номер, данные идут за ними.
    let both = DRAWING.replace("@binding(2)", "@binding(3)").replace(
        "var<immediate> params",
        "@group(0) @binding(2) var<storage, read> params",
    );
    let pipeline = build(&both).unwrap();
    assert_eq!(shape(pipeline.interface()), (ParameterSource::Buffer, 8, 1));
    let gap = DRAWING.replace("@binding(2)", "@binding(4)");
    assert!(build(&gap).is_err(), "номера буферов не подряд");
}

/// Состояние расчёта живёт дольше кадра: первый граф только заполняет буфер, запись запоминает его копию, а
/// рисует из неё уже другой кадр, когда сам буфер занят новым.
#[test]
fn a_state_outlives_its_frame_and_has_a_copy() {
    let mut lab = Lab::open();
    let (places, remembered) = (lab.places(), lab.places());
    let mut graph = Graph::default();
    graph.compute(lab.placing(&places));
    graph.hold(&places);
    let mut copied = Ok(());
    let gpu = lab.gpu.clone();
    let report = graph
        .run(&gpu, &mut lab.pool, |recorder| {
            copied = recorder.copy_buffer(&places, &remembered);
        })
        .unwrap();
    copied.unwrap();
    assert_eq!((report.executed, report.skipped), (1, 0));

    let mut graph = Graph::default();
    let draw = lab.drawing(&mut graph, vec![remembered]);
    graph.draw(draw);
    lab.run(graph).unwrap();
    lab.assert_every_copy_is_in_its_place();

    let small = gpu.create_storage(Purpose::Simulation, 8).unwrap();
    let mut refused = Ok(());
    Graph::default()
        .run(&gpu, &mut lab.pool, |recorder| {
            refused = recorder.copy_buffer(&places, &small);
        })
        .unwrap();
    assert!(refused.is_err(), "буферы разного размера");
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
