//! Прижать стороны прямоугольника к видимым краям. Сети видят кадр уменьшенным, поэтому углы от
//! них стоят с ошибкой в несколько пикселей, а настоящий край на картинке виден точно.
use super::shared;
use crate::{error::Result, tracking::numbers};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use projection::{Point, Quad};
use std::time::Duration;

/// Точек вдоль стороны и шагов поперёк неё.
const PLACES: usize = 64;
const STEPS: usize = 49;
/// Доля стороны у каждого угла, на которую не смотрим.
const MARGIN: f64 = 0.08;
const TABLE: usize = 4 * PLACES * STEPS;
/// Как далеко искать край: доля ширины кадра и доля короткой стороны самой поверхности.
const REACH_IN_FRAME: f64 = 0.012;
const REACH_IN_FACET: f64 = 0.12;
/// Слабее края не двигают сторону: там узор, а не граница.
const LEAST_EDGE: f64 = 0.33;

/// Один проход поиска. Числа говорят, насколько край у предела поиска должен быть заметнее
/// ближнего, чтобы его выбрали.
struct Pass {
    /// Какая доля досягаемости осматривается.
    reach: f64,
    shift_cost: f64,
    tilt_cost: f64,
}

const PASSES: [Pass; 2] = [
    // Наклон сторон рельеф знает лучше, чем их место.
    Pass {
        reach: 1.0,
        shift_cost: 0.25,
        tilt_cost: 0.4,
    },
    // Край уже найден: остаётся встать на него точно, без оглядки на прежнее место.
    Pass {
        reach: 0.25,
        shift_cost: 0.05,
        tilt_cost: 0.05,
    },
];

/// Дольше исправная видеокарта такой запрос не считает.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct Edges {
    gpu: Gpu,
    pipeline: ComputePipeline,
}

impl Edges {
    pub(super) fn new(gpu: Gpu) -> Result<Self> {
        let wgsl = format!(
            "const PLACES = {PLACES}u;\nconst STEPS = {STEPS}u;\nconst MARGIN = {MARGIN};\n{}",
            include_str!("shaders/edges.wgsl")
        );
        let pipeline = gpu.create_compute_pipeline(&ComputeSpec {
            label: "facets/edges",
            wgsl: &wgsl,
            entry: "main",
        })?;
        Ok(Self { gpu, pipeline })
    }

    /// Уточняет сразу все варианты: видеокарту ждём дважды, сколько бы их ни было. Отдаёт для
    /// каждого, насколько заметны его края, от нуля до единицы.
    pub(super) fn snap(&self, picture: &Texture, quads: &mut [Quad]) -> Result<Vec<f64>> {
        let size = picture.size();
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let aspect = height / width;
        let mut sides: Vec<(Quad, f64)> = quads
            .iter()
            .map(|quad| {
                let quad = quad.map(|corner| {
                    let [x, y] = shared(corner, aspect);
                    [x * width, y * height]
                });
                let shortest = quad.sides().into_iter().fold(f64::MAX, f64::min);
                let reach = (width * REACH_IN_FRAME).min(shortest * REACH_IN_FACET);
                (quad, reach.max(3.0))
            })
            .collect();
        let mut clarity = vec![0.0; quads.len()];
        for pass in &PASSES {
            let near: Vec<(Quad, f64)> = sides
                .iter()
                .map(|(quad, reach)| (*quad, reach * pass.reach))
                .collect();
            let tables = self.measure(picture, &near)?;
            let found = sides.iter_mut().zip(&mut clarity);
            for (((quad, reach), clarity), table) in found.zip(tables.as_chunks::<TABLE>().0) {
                (*quad, *clarity) = snapped(quad, (*reach * pass.reach, pass), table);
            }
        }
        for (quad, (snapped, _)) in quads.iter_mut().zip(sides) {
            *quad = snapped.map(|[x, y]| [x / width - 0.5, (y - height / 2.0) / width]);
        }
        Ok(clarity)
    }

    fn measure(&self, picture: &Texture, quads: &[(Quad, f64)]) -> Result<Vec<f32>> {
        let bytes = (quads.len() * TABLE * size_of::<f32>()) as u64;
        if bytes == 0 {
            return Ok(Vec::new());
        }
        let table: Buffer = self.gpu.create_storage(Purpose::Table, bytes)?;
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Поверхности: края");
        // Кадр в 4К размываем сильнее: край на нём шире.
        let blur = (f64::from(picture.size().width) / 1600.0).max(0.7);
        for (index, (quad, reach)) in quads.iter().enumerate() {
            let corners = quad.0.into_iter().flat_map(numbers);
            let mut parameters: Vec<u8> = corners.chain(numbers([*reach, blur])).collect();
            parameters.extend(((index * TABLE) as u32).to_le_bytes());
            // Блок параметров шейдера кратен шестнадцати байтам.
            parameters.resize(parameters.len().next_multiple_of(16), 0);
            recorder.dispatch(&Dispatch {
                pipeline: &self.pipeline,
                textures: &[picture],
                buffers: &[&table],
                parameters: &parameters,
                groups: [(TABLE as u32).div_ceil(64), 1, 1],
            })?;
        }
        let from = Slice {
            buffer: &table,
            offset: 0,
        };
        let download = recorder.download(from, bytes)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        Ok(bytemuck::cast_slice(bytes).to_vec())
    }
}

/// Прямая через две точки: `x * a + y * b + c = 0`.
type Line = [f64; 3];

/// Четыре стороны на своих краях, а углы — там, где стороны пересеклись. Рядом — насколько края
/// заметны.
fn snapped(quad: &Quad, (reach, pass): (f64, &Pass), table: &[f32]) -> (Quad, f64) {
    let mut clarity = 0.0;
    let lines: [Line; 4] = std::array::from_fn(|side| {
        let (from, to) = (quad.0[side], quad.0[(side + 1) % 4]);
        let part = &table[side * PLACES * STEPS..][..PLACES * STEPS];
        let ([near, far], strength) = strongest_edge(part, reach, pass).unwrap_or_default();
        clarity += strength / 4.0;
        let length = (to[0] - from[0]).hypot(to[1] - from[1]).max(1e-9);
        let across = [(to[1] - from[1]) / length, (from[0] - to[0]) / length];
        let moved = |[x, y]: Point, shift: f64| [x + across[0] * shift, y + across[1] * shift];
        line(moved(from, near), moved(to, far))
    });
    let corners = std::array::from_fn(|index| crossing(lines[(index + 3) % 4], lines[index]));
    let found = Quad(corners);
    let jump = |(a, b): (&Point, &Point)| (a[0] - b[0]).hypot(a[1] - b[1]);
    let farthest = found.0.iter().zip(&quad.0).map(jump).fold(0.0, f64::max);
    // Почти параллельные соседние стороны пересекаются где попало.
    if found.is_visible_plane() && farthest < reach * 2.5 {
        (found, clarity)
    } else {
        (*quad, 0.0)
    }
}

fn line(a: Point, b: Point) -> Line {
    [a[1] - b[1], b[0] - a[0], a[0] * b[1] - a[1] * b[0]]
}

fn crossing(a: Line, b: Line) -> Point {
    let whole = a[0] * b[1] - a[1] * b[0];
    [
        (a[1] * b[2] - a[2] * b[1]) / whole,
        (a[2] * b[0] - a[0] * b[2]) / whole,
    ]
}

/// На сколько сдвинуть начало и конец стороны, чтобы она легла на самый заметный ровный край, и
/// насколько он заметен. `None` — рядом нет края.
fn strongest_edge(table: &[f32], reach: f64, pass: &Pass) -> Option<([f64; 2], f64)> {
    let middle = (STEPS / 2) as f64;
    // Один яркий блик не должен перевесить длинный ровный край.
    let mut strengths: Vec<f32> = table.iter().map(|change| change.abs()).collect();
    let loud = strengths.len() * 9 / 10;
    let cap = *strengths.select_nth_unstable_by(loud, f32::total_cmp).1;
    if cap <= 1e-6 {
        return None;
    }
    let rows = table.as_chunks::<STEPS>().0;
    let steepest = (middle * 0.6) as i32;
    let mut best = (LEAST_EDGE, None);
    for shift in 0..STEPS {
        let shift = shift as f64 - middle;
        for tilt in (-steepest..=steepest).map(f64::from) {
            let (mut sum, mut count) = (0.0, 0_usize);
            for (place, row) in rows.iter().enumerate() {
                let share = place as f64 / (PLACES - 1) as f64 * 2.0 - 1.0;
                let step = shift + tilt * share * (1.0 - 2.0 * MARGIN) + middle;
                if let Some(change) = row.get(step.round().max(-1.0) as usize)
                    && step > -0.5
                {
                    sum += f64::from((change / cap).clamp(-1.0, 1.0));
                    count += 1;
                }
            }
            if count * 5 < PLACES * 4 {
                continue;
            }
            let cost =
                pass.shift_cost * shift.abs() / middle + pass.tilt_cost * tilt.abs() / middle;
            let strength = (sum / count as f64).abs() * (1.0 - cost);
            if strength > best.0 {
                best = (strength, Some([shift - tilt, shift + tilt]));
            }
        }
    }
    let (strength, ends) = best;
    ends.map(|ends| (ends.map(|end| end / middle * reach), strength))
}
