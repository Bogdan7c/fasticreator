//! Распрямлённый вид поверхности на видеокарте. Кадры остаются в видеопамяти, процессору приходит
//! только карта отличий.
use super::{MARGIN, POINTS, SIDE, whole_view};
use crate::{error::Result, tracking::numbers};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use projection::{Projection, Quad};
use std::time::Duration;

/// По стольким кадрам узнают чистую поверхность: больше ничего не добавляет, а память растёт.
pub(super) const SAMPLES: usize = 25;
/// Клеток света по стороне вида.
const CELLS: usize = 16;
const BINS: usize = 128;
/// Насколько точка может отличаться от чистой, чтобы судить по ней о свете: от грубого к точному.
const NEAR: [f32; 3] = [0.14, 0.08, 0.06];
/// Дольше исправная видеокарта один кадр не считает.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct FlatView {
    gpu: Gpu,
    flat: ComputePipeline,
    plate_of: ComputePipeline,
    count_bins: ComputePipeline,
    find_middle: ComputePipeline,
    gather: ComputePipeline,
    differ: ComputePipeline,
    /// Кадры для чистой поверхности, а за ними место под нынешний.
    views: Buffer,
    plate: Buffer,
    light: Buffer,
    bins: Buffer,
    answer: Buffer,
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
            plate_of: build("plate", include_str!("shaders/plate.wgsl"), "main")?,
            count_bins: build("count_bins", &light, "count_bins")?,
            find_middle: build("find_middle", &light, "find_middle")?,
            gather: build("gather", &light, "gather")?,
            differ: build("differ", &differ, "main")?,
            views: storage((SAMPLES + 1) * POINTS)?,
            plate: storage(POINTS * 4)?,
            light: storage(CELLS * CELLS * 4 * 2)?,
            bins: storage(BINS)?,
            answer: storage(POINTS / 4)?,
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
        let mut recorder = self.gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.plate_of,
            textures: &[],
            buffers: &[&self.views, &self.plate],
            parameters: &(count as u32).to_le_bytes(),
            groups: [(POINTS as u32).div_ceil(64), 1, 1],
        })?;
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

    /// Во сколько раз каждая точка отличается от чистой сильнее обычного, по 16 на единицу.
    /// `None` — поверхность не распрямить.
    pub(super) fn strangeness(&self, picture: &Texture, surface: &Quad) -> Result<Option<Vec<u8>>> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Накидка");
        if !self.flatten(&mut recorder, SAMPLES, picture, surface)? {
            recorder.end_span(span);
            recorder.submit()?;
            return Ok(None);
        }
        recorder.clear_buffer(&self.bins);
        let points = (POINTS as u32).div_ceil(64);
        let cells = (CELLS as u32).div_ceil(8);
        let mut step = |pipeline, near: f32, half: u32, groups| {
            let mut parameters = ((SAMPLES * POINTS) as u32).to_le_bytes().to_vec();
            parameters.extend(near.to_le_bytes());
            parameters.extend(half.to_le_bytes());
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
                parameters: &parameters,
                groups,
            })
        };
        step(&self.count_bins, 0.0, 0, [points, 1, 1])?;
        step(&self.find_middle, 0.0, 0, [1, 1, 1])?;
        let mut half = 0;
        for near in NEAR {
            step(&self.gather, near, half, [cells, cells, 1])?;
            half = 1 - half;
        }
        step(&self.differ, 0.0, half, [points.div_ceil(4), 1, 1])?;
        let from = Slice {
            buffer: &self.answer,
            offset: 0,
        };
        let download = recorder.download(from, POINTS as u64)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        let bytes = download.read(&self.gpu, submission, PATIENCE)?;
        Ok(Some(bytes.to_vec()))
    }
}
