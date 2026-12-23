//! Распрямлённый вид поверхности на видеокарте. Кадры остаются в видеопамяти, процессору приходит
//! только карта отличий.
use super::{
    CELLS, MARGIN, POINTS, SIDE,
    optics::{EdgeCount, FrameEdges, VOTES},
    whole_view,
};
use crate::{error::Result, tracking::numbers};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use projection::{Projection, Quad};
use std::time::Duration;

/// По стольким кадрам узнают чистую поверхность: больше ничего не добавляет, а память растёт.
pub(super) const SAMPLES: usize = 25;
const BINS: usize = 128;
/// Насколько точка может отличаться от чистой, чтобы судить по ней о свете: от грубого к точному.
const NEAR: [f32; 3] = [0.14, 0.08, 0.06];
/// То же, когда свет ищут множителем.
const SAME_COLOR: f32 = 0.14;
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct FlatView {
    gpu: Gpu,
    flat: ComputePipeline,
    middle_of: ComputePipeline,
    most_usual: ComputePipeline,
    relight: ComputePipeline,
    count_bins: ComputePipeline,
    find_middle: ComputePipeline,
    gather: ComputePipeline,
    weigh: ComputePipeline,
    differ: ComputePipeline,
    /// Кадры для чистой поверхности, а за ними место под нынешний.
    views: Buffer,
    plate: Buffer,
    light: Buffer,
    bins: Buffer,
    answer: Buffer,
    edges: EdgeCount,
}

/// Во сколько раз каждая клетка светлее обычного, по каналам.
pub(super) type Gains = Vec<[f32; 3]>;

/// Что видно в одном кадре.
pub(super) struct Seen {
    /// Во сколько раз каждая точка отличается от чистой сильнее обычного, по 16 на единицу.
    pub(super) strangeness: Vec<u8>,
    pub(super) gains: Gains,
    pub(super) edges: FrameEdges,
}

impl FlatView {
    pub(super) fn new(gpu: Gpu) -> Result<Self> {
        let sizes = format!(
            "const SIDE = {SIDE}u;\nconst MOST = {SAMPLES};\nconst CELLS = {CELLS}u;\n\
             const BINS = {BINS}u;\n"
        );
        let shared = include_str!("shaders/shared.wgsl");
        let build = |label: &str, text: &str, entry: &str| {
            gpu.create_compute_pipeline(&ComputeSpec {
                label: &format!("veils/{label}"),
                wgsl: &format!("{sizes}{text}"),
                entry,
            })
        };
        let light = format!("{shared}\n{}", include_str!("shaders/light.wgsl"));
        let differ = format!("{shared}\n{}", include_str!("shaders/differ.wgsl"));
        let storage = |numbers: usize| gpu.create_storage(Purpose::Table, numbers as u64 * 4);
        gpu.make_room(((SAMPLES + 6) * POINTS * 4) as u64)?;
        Ok(Self {
            flat: build("flat", include_str!("shaders/flat.wgsl"), "main")?,
            middle_of: build("middle_of", include_str!("shaders/plate.wgsl"), "middle_of")?,
            most_usual: build(
                "most_usual",
                include_str!("shaders/plate.wgsl"),
                "most_usual",
            )?,
            relight: build("relight", include_str!("shaders/relight.wgsl"), "main")?,
            count_bins: build("count_bins", &light, "count_bins")?,
            find_middle: build("find_middle", &light, "find_middle")?,
            gather: build("gather", &light, "gather")?,
            weigh: build("weigh", &light, "weigh")?,
            differ: build("differ", &differ, "main")?,
            views: storage((SAMPLES + 1) * POINTS)?,
            plate: storage(POINTS * 4)?,
            light: storage(CELLS * CELLS * 4 * 2)?,
            bins: storage(BINS)?,
            answer: storage(POINTS / 4)?,
            edges: EdgeCount::new(&gpu)?,
            gpu,
        })
    }

    /// Запоминает кадр номер `slot` из тех, по которым узнают чистую поверхность. `surface` — углы
    /// в долях ширины картинки. `false` — поверхность стоит так, что её не распрямить.
    pub(super) fn sample(&self, slot: usize, picture: &Texture, surface: &Quad) -> Result<bool> {
        let mut recorder = self.gpu.recorder()?;
        let is_flat = self.flatten(&mut recorder, slot, picture, surface)?;
        recorder.submit()?;
        Ok(is_flat)
    }

    fn flatten(
        &self,
        recorder: &mut gpu::Recorder,
        slot: usize,
        picture: &Texture,
        surface: &Quad,
    ) -> Result<bool> {
        let size = picture.size();
        let (width, height) = (f64::from(size.width), f64::from(size.height));
        let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        let view = whole_view(surface)
            .map(|view| view.map(|[x, y]| [x * width + width / 2.0, y * width + height / 2.0]));
        let Some(to_picture) = view.and_then(|view| Projection::between(&square, &view)) else {
            return Ok(false);
        };
        let rows = to_picture.rows().into_iter();
        let mut parameters: Vec<u8> = rows
            .flat_map(|[x, y, whole]| numbers([x, y]).chain(numbers([whole, 0.0])))
            .collect();
        parameters.extend(((slot * POINTS) as u32).to_le_bytes());
        parameters.resize(parameters.len().next_multiple_of(16), 0);
        let side = (SIDE as u32).div_ceil(8);
        recorder.dispatch(&Dispatch {
            pipeline: &self.flat,
            textures: &[picture],
            buffers: &[&self.views],
            parameters: &parameters,
            groups: [side, side, 1],
        })?;
        Ok(true)
    }

    /// Узнаёт чистую поверхность по первым `count` кадрам. Отдаёт её обычный разброс: насколько
    /// средняя точка отличается сама от себя, от нуля до единицы.
    pub(super) fn learn(&self, count: usize) -> Result<f32> {
        let points = (POINTS as u32).div_ceil(64);
        let mut recorder = self.gpu.recorder()?;
        let settle = |recorder: &mut gpu::Recorder, pipeline| {
            recorder.dispatch(&Dispatch {
                pipeline,
                textures: &[],
                buffers: &[&self.views, &self.plate],
                parameters: &(count as u32).to_le_bytes(),
                groups: [points, 1, 1],
            })
        };
        settle(&mut recorder, &self.middle_of)?;
        // Одна запись на все кадры заняла бы видеокарту надолго.
        recorder.submit()?;
        for slot in 0..count {
            let mut recorder = self.gpu.recorder()?;
            let half = self.find_light(&mut recorder, slot)?;
            let start = ((slot * POINTS) as u32).to_le_bytes();
            recorder.dispatch(&Dispatch {
                pipeline: &self.relight,
                textures: &[],
                buffers: &[&self.views, &self.light],
                parameters: &[start, half.to_le_bytes()].concat(),
                groups: [points, 1, 1],
            })?;
            recorder.submit()?;
        }
        let mut recorder = self.gpu.recorder()?;
        settle(&mut recorder, &self.most_usual)?;
        let from = Slice {
            buffer: &self.plate,
            offset: 0,
        };
        let download = recorder.download(from, self.plate.size())?;
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        // Поле вокруг не в счёт: там чужой фон, и он движется.
        let is_own = |side: usize| {
            let share = side as f64 / SIDE as f64;
            (MARGIN..1.0 - MARGIN).contains(&share)
        };
        let points = bytemuck::cast_slice::<_, [f32; 4]>(bytes)
            .iter()
            .enumerate();
        let own = points.filter(|(point, _)| is_own(point % SIDE) && is_own(point / SIDE));
        let known = own.map(|(_, it)| it[3]).filter(|spread| *spread >= 0.0);
        let mut spreads: Vec<f32> = known.collect();
        if spreads.is_empty() {
            return Ok(0.0);
        }
        let middle = spreads.len() / 2;
        Ok(*spreads.select_nth_unstable_by(middle, f32::total_cmp).1)
    }

    /// Насколько кадр `slot` светлее чистой поверхности в каждой её части. Отдаёт половину буфера,
    /// где лежит ответ.
    fn find_light(&self, recorder: &mut gpu::Recorder, slot: usize) -> Result<u32> {
        let points = (POINTS as u32).div_ceil(64);
        let cells = (CELLS as u32).div_ceil(8);
        recorder.clear_buffer(&self.bins);
        self.compare(recorder, &self.count_bins, (slot, 0.0, 0), [points, 1, 1])?;
        self.compare(recorder, &self.find_middle, (slot, 0.0, 0), [1, 1, 1])?;
        let mut half = 0;
        for near in NEAR {
            let place = (slot, near, half);
            self.compare(recorder, &self.gather, place, [cells, cells, 1])?;
            half = 1 - half;
        }
        Ok(half)
    }

    /// Один шаг сравнения кадра с чистой поверхностью: `slot`, допуск и половина буфера света, из
    /// которой читают.
    fn compare(
        &self,
        recorder: &mut gpu::Recorder,
        pipeline: &ComputePipeline,
        (slot, near, half): (usize, f32, u32),
        groups: [u32; 3],
    ) -> Result<()> {
        let start = ((slot * POINTS) as u32).to_le_bytes();
        recorder.dispatch(&Dispatch {
            pipeline,
            textures: &[],
            buffers: &[
                &self.views,
                &self.plate,
                &self.light,
                &self.bins,
                &self.answer,
            ],
            parameters: &[start, near.to_le_bytes(), half.to_le_bytes()].concat(),
            groups,
        })?;
        Ok(())
    }

    /// Сравнивает кадр с чистой поверхностью. `None` — её не распрямить.
    pub(super) fn look(&self, picture: &Texture, surface: &Quad) -> Result<Option<Seen>> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Накидка");
        if !self.flatten(&mut recorder, SAMPLES, picture, surface)? {
            recorder.end_span(span);
            recorder.submit()?;
            return Ok(None);
        }
        let half = self.find_light(&mut recorder, SAMPLES)?;
        let points = (POINTS as u32).div_ceil(256);
        self.compare(
            &mut recorder,
            &self.differ,
            (SAMPLES, 0.0, half),
            [points, 1, 1],
        )?;
        // Разность уже никому не нужна: множитель встаёт на место черновой половины.
        let cells = (CELLS as u32).div_ceil(8);
        self.compare(
            &mut recorder,
            &self.weigh,
            (SAMPLES, SAME_COLOR, half),
            [cells, cells, 1],
        )?;
        self.edges.record(&mut recorder, picture, surface)?;
        let mut take = |buffer, offset, bytes| recorder.download(Slice { buffer, offset }, bytes);
        let light_bytes = (CELLS * CELLS * 16) as u64;
        let strangeness = take(&self.answer, 0, POINTS as u64)?;
        let light = take(&self.light, u64::from(1 - half) * light_bytes, light_bytes)?;
        let votes = take(&self.edges.votes, 0, VOTES as u64 * 4)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        let light = light.read(&self.gpu, submission, PATIENCE)?;
        let gains = bytemuck::cast_slice::<_, [f32; 4]>(light).iter();
        Ok(Some(Seen {
            gains: gains
                .map(|[red, green, blue, _]| [*red, *green, *blue])
                .collect(),
            edges: FrameEdges::read(bytemuck::cast_slice(
                votes.read(&self.gpu, submission, PATIENCE)?,
            )),
            strangeness: strangeness.read(&self.gpu, submission, PATIENCE)?.to_vec(),
        }))
    }
}
