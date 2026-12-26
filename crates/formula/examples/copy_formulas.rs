//! Где считать формулу копии: у каждой вершины заново или один раз на копию отдельным проходом.
//!
//! `cargo run --release -p formula --example copy_formulas`. Время — по часам видеокарты, медиана двадцати
//! кадров. Вершин у копии бывает четыре (картинка), около сотни (буква) и тысячи (модель).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use formula::{
    Formula, Input, Kind, Repeats, Version, Words,
    wgsl::{LIBRARY, OtherMoments},
};
use gpu::{
    Blend, CanvasPool, Compute, ComputePipeline, ComputeSpec, Draw, Format, Gpu, Graph, Load,
    Pipeline, PipelineSpec, Purpose, Sampler, Size, Topology, Validation,
};
use std::{num::NonZeroU32, time::Duration};

const WAIT: Duration = Duration::from_secs(20);
const FRAMES: usize = 20;
const SCREEN: Size = Size::new(1920, 1080);

/// Формула примерно из стольких действий: волны, сложенные друг с другом.
fn formula_of(operations: usize) -> Formula {
    let waves = (0..operations / 6)
        .map(|wave| format!("sin(index * 0.{:03} + time * {wave}) * 3", wave + 11))
        .collect::<Vec<_>>();
    let words = Words {
        own: Kind::Number,
        references: &[],
        repeats: Repeats::PerCopy,
    };
    Formula::new(&waves.join(" + "), &words, Version::CURRENT).expect("формула понятна")
}

fn call(formula: &Formula) -> String {
    let inputs = formula.inputs().iter().map(|input| match input {
        Input::Index => "f32(copy)",
        Input::Time => "params.time",
        _ => "0.0",
    });
    format!("told({})[0]", inputs.collect::<Vec<_>>().join(", "))
}

struct Bench {
    gpu: Gpu,
    pool: CanvasPool,
}

impl Bench {
    /// Рисование: `value` — откуда вершина берёт ответ формулы.
    fn drawing(&self, functions: &str, value: &str, reads_buffer: bool) -> Pipeline {
        let places = if reads_buffer {
            "@group(0) @binding(2) var<storage, read> places: array<f32>;"
        } else {
            ""
        };
        let wgsl = format!(
            "{LIBRARY}{functions}
struct Params {{ time: f32, vertices: f32 }}
var<immediate> params: Params;
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var reading: sampler;
{places}
struct Spot {{ @builtin(position) position: vec4f, @location(0) shade: f32 }}
@vertex fn place(@builtin(vertex_index) corner: u32, @builtin(instance_index) copy: u32) -> Spot {{
    let value = {value};
    // Копия мала: мерим вершины, а не заливку.
    let angle = f32(corner) * 2.4 + value;
    let middle = vec2f(f32(copy % 640u) / 320.0 - 1.0, f32(copy / 640u % 360u) / 180.0 - 1.0);
    return Spot(vec4f(middle + vec2f(cos(angle), sin(angle)) * 0.001, 0.0, 1.0), value);
}}
@fragment fn paint(spot: Spot) -> @location(0) vec4f {{ return vec4f(fract(spot.shade)); }}"
        );
        self.gpu
            .create_pipeline(&PipelineSpec {
                label: "копии",
                wgsl: &wgsl,
                vertex_entry: "place",
                fragment_entry: "paint",
                vertices: None,
                topology: Topology::TriangleStrip,
                blend: Blend::Replace,
                target: Format::Rgba8,
            })
            .unwrap()
    }

    fn counting(&self, functions: &str, value: &str) -> ComputePipeline {
        let wgsl = format!(
            "{LIBRARY}{functions}
struct Params {{ time: f32, vertices: f32 }}
var<immediate> params: Params;
@group(0) @binding(0) var<storage, read_write> places: array<f32>;
@compute @workgroup_size(64) fn count(@builtin(global_invocation_id) id: vec3u) {{
    let copy = id.x;
    if copy < arrayLength(&places) {{ places[copy] = {value}; }}
}}"
        );
        let spec = ComputeSpec {
            label: "формула",
            wgsl: &wgsl,
            entry: "count",
        };
        self.gpu.create_compute_pipeline(&spec).unwrap()
    }

    /// Миллисекунды видеокарты на кадр.
    fn time(&mut self, operations: usize, vertices: u32, copies: u32, apart: bool) -> f64 {
        let formula = formula_of(operations);
        let functions = formula.wgsl("told", OtherMoments::Unknown).unwrap();
        let answer = call(&formula);
        let value = if apart { "places[copy]" } else { &answer };
        let drawing = self.drawing(&functions, value, apart);
        let counting = apart.then(|| self.counting(&functions, &answer));
        let places = self
            .gpu
            .create_storage(Purpose::Table, u64::from(copies) * 4)
            .unwrap();
        let screen = self
            .gpu
            .create_texture(Purpose::Picture, SCREEN, Format::Rgba8)
            .unwrap();
        let dot = self
            .gpu
            .upload_texture(Purpose::Source, Size::new(1, 1), Format::Rgba8, &[0; 4], 4)
            .unwrap();
        self.gpu.take_timings();
        for number in 0..FRAMES {
            let mut graph = Graph::default();
            let parameters: Vec<u8> = [number as f32 / 60.0, vertices as f32]
                .iter()
                .flat_map(|part| part.to_ne_bytes())
                .collect();
            if let Some(counting) = &counting {
                graph.compute(Compute {
                    label: "формула".into(),
                    pipeline: counting.clone(),
                    inputs: Vec::new(),
                    buffers: vec![places.clone()],
                    parameters: parameters.clone(),
                    groups: [copies.div_ceil(64), 1, 1],
                });
            }
            let (target, input) = (graph.external(&screen), graph.external(&dot));
            graph.draw(Draw {
                label: "копии".into(),
                pipeline: drawing.clone(),
                target,
                load: Load::Clear([0.0; 4]),
                inputs: vec![input],
                sampler: Sampler::LINEAR,
                parameters,
                vertices,
                copies: NonZeroU32::new(copies).unwrap(),
                buffers: if apart {
                    vec![places.clone()]
                } else {
                    Vec::new()
                },
                bands: Draw::WHOLE,
            });
            let report = graph.run(&self.gpu, &mut self.pool, |_| ()).unwrap();
            self.gpu.wait(report.submission, WAIT).unwrap();
        }
        let mut frames: Vec<f64> = self
            .gpu
            .take_timings()
            .iter()
            .map(|timing| {
                let spans = timing.spans.iter();
                spans.map(|span| span.milliseconds).sum()
            })
            .collect();
        frames.sort_by(f64::total_cmp);
        frames[frames.len() / 2]
    }
}

fn main() {
    let gpu = Gpu::headless(Validation::from_environment()).expect("нужен Vulkan 1.3");
    gpu.set_profiling(true);
    let mut bench = Bench {
        gpu,
        pool: CanvasPool::default(),
    };
    println!("действий  вершин   копий   в вершинах   отдельно");
    for operations in [100, 1000] {
        // Вершин всего поровну: иначе самый большой случай занял бы видеокарту надолго.
        for (vertices, copies) in [(4, 100_000), (100, 10_000), (10_000, 100)] {
            let inline = bench.time(operations, vertices, copies, false);
            let apart = bench.time(operations, vertices, copies, true);
            println!("{operations:>8} {vertices:>7} {copies:>7} {inline:>9.2} мс {apart:>7.2} мс");
        }
    }
}
