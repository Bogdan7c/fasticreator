//! Края кадра, которых камера в этот миг не сняла, но сняла чуть раньше или чуть позже.
//!
//! Одного движения камеры для этого мало: ближние предметы едут иначе дальних, и на шве они
//! ломались бы. Поэтому у шва, где видны оба кадра, ищется местный сдвиг соседа, и он плавно
//! продолжается наружу.
use super::{
    grid,
    reach::{PROBES, Reach},
    watch::Pose,
};
use crate::{
    error::Result,
    tracking::{motion::Motion, numbers},
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Format, Gpu, Purpose, Recorder, Size, Slice,
    Texture,
};
use std::time::Duration;

/// На сколько холст шире кадра с каждой стороны, в долях стороны.
pub(crate) const MARGIN: f64 = 0.2;
/// Узлы поля сдвигов на всём холсте.
const NODES: [usize; 2] = [48, 28];
/// Дальше этого, в ширинах картинки, сосед от общего движения не отходит.
const FARTHEST: f64 = 0.06;
/// Ширина маленькой яркости.
const SMALL_WIDTH: u32 = 320;
/// Половина окна сравнения, в отсчётах.
const WINDOW: usize = 5;
/// Насколько соседи заходят под сам кадр и на какой ширине они сходят на нет, в ширинах картинки.
const OVERLAP: f64 = 0.02;
const FEATHER: f64 = 0.02;
/// Глубже этого, в ширинах картинки, сдвиги не ищутся: края от них не зависят.
const DEEPEST: f64 = 0.09;
/// Меньший вес — это место, которого не видел никто.
const LEAST_WEIGHT: f64 = 1e-6;
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Что надо помнить о кадре, чтобы сравнивать с ним другие. Сама картинка сюда не входит: она
/// занимает в полсотни раз больше памяти.
pub(super) struct Seen {
    luma: Buffer,
    pub(super) pose: Pose,
}

/// Соседний кадр, из которого берут недостающее.
pub(super) struct Donor<'a> {
    pub(super) seen: &'a Seen,
    pub(super) picture: &'a Texture,
    /// Чем ближе сосед по времени, тем больше ему веры.
    pub(super) weight: f64,
}

/// Холст вокруг кадра и то, насколько ему можно верить.
pub(super) struct Rim {
    pub(super) canvas: Texture,
    pub(super) reach: Reach,
}

pub(super) struct RimPainter {
    gpu: Gpu,
    luma: ComputePipeline,
    matching: ComputePipeline,
    spread: ComputePipeline,
    lay: ComputePipeline,
    finish: ComputePipeline,
    measure: ComputePipeline,
    aspect: f64,
    small: [u32; 2],
    canvas_size: Size,
    found: Buffer,
    field: Buffer,
    canvas: Buffer,
    rows: Buffer,
    rays: Buffer,
}

impl RimPainter {
    /// `frame` — размер кадров, которые придут.
    pub(super) fn new(gpu: Gpu, frame: Size) -> Result<Self> {
        let aspect = f64::from(frame.height) / f64::from(frame.width);
        let small = [
            SMALL_WIDTH,
            (f64::from(SMALL_WIDTH) * aspect).round().max(1.0) as u32,
        ];
        let wide = |side: u32| (f64::from(side) * (1.0 + 2.0 * MARGIN) / 2.0).round() as u32 * 2;
        let canvas_size = Size::new(wide(frame.width), wide(frame.height));
        let constants = format!(
            "const MARGIN = {MARGIN};\nconst NODES = vec2u({}u, {}u);\nconst FARTHEST = {FARTHEST};\n\
             const SMALL = vec2u({}u, {}u);\nconst WINDOW = {WINDOW};\nconst OVERLAP = {OVERLAP};\n\
             const FEATHER = {FEATHER};\nconst DEEPEST = {DEEPEST};\nconst CANVAS = vec2u({}u, {}u);\n\
             const RAYS = {PROBES}u;\nconst LEAST = {LEAST_WEIGHT:?};\n",
            NODES[0], NODES[1], small[0], small[1], canvas_size.width, canvas_size.height,
        );
        let shared = include_str!("shaders/rim_shared.wgsl");
        let build = |label: &str, parts: &[&str]| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: &format!("steady/{label}"),
                wgsl: &format!("{constants}{}", parts.join("\n")),
                entry: "main",
            })
        };
        let pixels = u64::from(canvas_size.width) * u64::from(canvas_size.height);
        let nodes = (NODES[0] * NODES[1]) as u64;
        gpu.make_room(pixels * 24)?;
        Ok(Self {
            luma: build("rim_luma", &[include_str!("shaders/rim_luma.wgsl")])?,
            matching: build(
                "rim_match",
                &[shared, include_str!("shaders/rim_match.wgsl")],
            )?,
            spread: build("rim_spread", &[include_str!("shaders/rim_spread.wgsl")])?,
            lay: build("rim_lay", &[shared, include_str!("shaders/rim_lay.wgsl")])?,
            measure: build(
                "rim_reach",
                &[shared, include_str!("shaders/rim_reach.wgsl")],
            )?,
            finish: build("rim_finish", &[include_str!("shaders/rim_finish.wgsl")])?,
            aspect,
            small,
            canvas_size,
            found: gpu.create_storage(Purpose::Table, nodes * 16)?,
            field: gpu.create_storage(Purpose::Table, nodes * 16)?,
            canvas: gpu.create_storage(Purpose::Table, pixels * 16)?,
            rows: gpu.create_storage(Purpose::Table, pixels * 8)?,
            rays: gpu.create_storage(Purpose::Table, PROBES as u64 * 8)?,
            gpu,
        })
    }

    pub(super) const fn canvas_size(&self) -> Size {
        self.canvas_size
    }

    pub(super) fn see(&self, picture: &Texture, pose: Pose) -> Result<Seen> {
        let [width, height] = self.small;
        let bytes = u64::from(width) * u64::from(height) * 4;
        let luma = self.gpu.create_storage(Purpose::Table, bytes)?;
        let mut recorder = self.gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.luma,
            textures: &[picture],
            buffers: &[&luma],
            parameters: &[],
            groups: [width.div_ceil(8), height.div_ceil(8), 1],
        })?;
        recorder.submit()?;
        Ok(Seen { luma, pose })
    }

    /// Собирает холст вокруг кадра `now` из соседей. Середина холста пуста: там сам кадр.
    pub(super) fn paint(&self, now: &Seen, donors: &[Donor<'_>]) -> Result<Rim> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Края кадра");
        recorder.clear_buffer(&self.canvas);
        for donor in donors {
            self.lay(&mut recorder, now, donor)?;
        }
        let groups = canvas_groups(self.canvas_size);
        recorder.dispatch(&Dispatch {
            pipeline: &self.finish,
            textures: &[],
            buffers: &[&self.canvas, &self.rows],
            parameters: &[],
            groups,
        })?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.measure,
            textures: &[],
            buffers: &[&self.canvas, &now.luma, &self.rays],
            parameters: &self.parameters(&Motion::STILL, 1.0),
            groups: [(PROBES as u32).div_ceil(16), 1, 1],
        })?;
        let size = self.canvas_size;
        let canvas = self
            .gpu
            .create_texture(Purpose::Canvas, size, Format::Rgba16Float)?;
        let rows = Slice {
            buffer: &self.rows,
            offset: 0,
        };
        recorder.fill_from(&canvas, rows)?;
        let rays = Slice {
            buffer: &self.rays,
            offset: 0,
        };
        let download = recorder.download(rays, self.rays.size())?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        let numbers = bytes.as_chunks::<4>().0;
        let number = |place: usize| f32::from_le_bytes(numbers[place]);
        let rays = std::array::from_fn(|ray| [number(ray * 2), number(ray * 2 + 1)]);
        Ok(Rim {
            canvas,
            reach: Reach::trusted(&rays),
        })
    }

    /// Находит, где сосед сходится с кадром, и кладёт его на холст.
    fn lay(&self, recorder: &mut Recorder, now: &Seen, donor: &Donor<'_>) -> Result<()> {
        let Some(between) = between(&now.pose, &donor.seen.pose) else {
            return Ok(());
        };
        let guess = self.guess(&now.pose, &donor.seen.pose, &between)?;
        let nodes = [NODES[0] as u32, NODES[1] as u32, 4].map(|it| it.div_ceil(4));
        let parameters = self.parameters(&between, donor.weight);
        recorder.dispatch(&Dispatch {
            pipeline: &self.matching,
            textures: &[&guess],
            buffers: &[&now.luma, &donor.seen.luma, &self.found],
            parameters: &parameters,
            groups: nodes,
        })?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.spread,
            textures: &[&guess],
            buffers: &[&self.found, &self.field],
            parameters: &[],
            groups: nodes,
        })?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.lay,
            textures: &[donor.picture],
            buffers: &[&self.field, &self.canvas],
            parameters: &parameters,
            groups: canvas_groups(self.canvas_size),
        })?;
        Ok(())
    }

    fn parameters(&self, between: &Motion, weight: f64) -> Vec<u8> {
        let [across, down, _] = between.projection().rows();
        let mut parameters = Vec::with_capacity(48);
        for [x, y, whole] in [across, down] {
            parameters.extend(numbers([x, y]).chain(numbers([whole, 0.0])));
        }
        parameters.extend(numbers([self.aspect, weight]).chain(numbers([0.0; 2])));
        parameters
    }

    /// Насколько сосед в каждом узле расходится с общим движением: это уже известно из замера.
    fn guess(&self, now: &Pose, donor: &Pose, between: &Motion) -> Result<Texture> {
        let code = |shift: f64| {
            let share = (shift / FARTHEST).clamp(-1.0, 1.0);
            (32767.5 + share * 32767.5).round() as u16
        };
        let whole = 1.0 + 2.0 * MARGIN;
        let mut bytes = Vec::with_capacity(NODES[0] * NODES[1] * 8);
        for row in 0..NODES[1] {
            for column in 0..NODES[0] {
                let place = [
                    (column as f64 / (NODES[0] - 1) as f64 - 0.5) * whole,
                    (row as f64 / (NODES[1] - 1) as f64 - 0.5) * whole * self.aspect,
                ];
                let there = seen_by(now, donor, self.aspect, place);
                let plain = between.apply(place);
                for shift in [there[0] - plain[0], there[1] - plain[1]] {
                    bytes.extend(code(shift).to_le_bytes());
                }
                bytes.extend([0; 4]);
            }
        }
        let size = Size::new(NODES[0] as u32, NODES[1] as u32);
        let stride = NODES[0] * 8;
        Ok(self
            .gpu
            .upload_texture(Purpose::Table, size, Format::Rgba16, &bytes, stride)?)
    }
}

fn canvas_groups(size: Size) -> [u32; 3] {
    [size.width, size.height, 8].map(|it| it.div_ceil(8))
}

/// Движение камеры от кадра `now` к кадру `donor`.
pub(super) fn between(now: &Pose, donor: &Pose) -> Option<Motion> {
    Some(now.motion.back()?.then(&donor.motion))
}

/// Где на кадре `donor` место `place` кадра `now`. Оно может лежать и за его краем.
pub(super) fn seen_by(now: &Pose, donor: &Pose, aspect: f64, place: [f64; 2]) -> [f64; 2] {
    let own = grid::bend_at(&now.bends, aspect, place);
    let plain = [place[0] - own[0], place[1] - own[1]];
    let Some(between) = between(now, donor) else {
        return place;
    };
    let there = between.apply(plain);
    let bend = grid::bend_at(&donor.bends, aspect, there);
    [there[0] + bend[0], there[1] + bend[1]]
}
