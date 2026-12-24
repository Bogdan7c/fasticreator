//! Запись склейки и проверка, успевает ли кусок без неё.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, один кусок на процесс: см.
//! [`crate::films`]. Взвешивание ничего не кодирует, поэтому одному процессу по силам много кусков.
use super::{Printer, StackGrid, StackPrint, StackShelf, shelf::About, shelf::FILM};
use crate::{
    error::{EngineError, Result},
    films::{FilmStyle, FilmWriter},
    render::{FrameRenderer, RenderPace},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Gpu, Purpose, Slice, Texture};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Дольше исправная видеокарта кадр не рисует.
const PATIENCE: Duration = Duration::from_secs(60);
/// Сторона плитки, в которой ищется самая прозрачная точка.
const TILE: u32 = 32;
/// Плотнее этого пустот не видно ни глазу, ни режиму наложения.
const SOLID: f32 = 0.998;
/// Сколько кадров рисуется, чтобы узнать цену куска, и сколько первых не считаются: на них
/// открываются файлы и собираются шейдеры.
const WEIGHED: usize = 8;
const WARMING: usize = 3;

/// Какую склейку записать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackOrder {
    pub part: i64,
    /// Что должно получиться. Если монтаж успел стать другим, работа не начинается.
    pub print: StackPrint,
    pub size: PixelSize,
    pub style: FilmStyle,
}

/// Папка недописанного ролика: после сбоя или отмены её не остаётся.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        // После успеха папка уже носит другое имя.
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("Недописанные кадры не убраны: {error}");
        }
    }
}

/// Сводит дорожки куска от низа до нужной высоты и кладёт ролик на полку.
pub fn make_stack(
    gpu: &Gpu,
    shelf: &StackShelf,
    timeline: &Timeline,
    order: &StackOrder,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if shelf.has(order.print) {
        return Ok(());
    }
    let prints = Printer::default().part(timeline, order.part);
    let height = prints.iter().position(|print| *print == order.print);
    let Some(height) = height else {
        return Err(EngineError::InvalidRequest(
            "монтаж уже не тот, для которого просили кадры".into(),
        ));
    };
    let lower = Timeline {
        visual_tracks: timeline.visual_tracks[..height].to_vec(),
        ..timeline.clone()
    };
    let moments = StackGrid::of(timeline).moments(order.part, timeline.duration);
    let target = shelf.folder_of(order.print);
    let unfinished = Unfinished(target.with_extension(format!("{}.part", std::process::id())));
    std::fs::create_dir_all(&unfinished.0).map_err(|error| EngineError::Output {
        path: target,
        reason: error.to_string(),
    })?;
    // Кодер открывается раньше первого декодера и кончает работу раньше, чем закроется последний.
    let film = unfinished.0.join(FILM);
    let mut writer = FilmWriter::create(gpu.clone(), &film, order.size, order.style)?;
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let mut eye = SolidEye::new(gpu, order.size)?;
    let mut is_solid = true;
    for (number, at) in moments.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let canvas = renderer.canvas_frame(&lower, *at, order.size)?;
        if let Some(issue) = canvas.issues.into_iter().next() {
            // Испорченный кадр показали бы и после того, как причина исчезла.
            return Err(issue.error);
        }
        is_solid = is_solid && eye.sees_solid(gpu, &canvas.texture)?;
        writer.add(&canvas.texture)?;
        progress((number + 1) as f32 / moments.len() as f32);
    }
    writer.finish()?;
    let about = About {
        width: order.size.width,
        height: order.size.height,
        frames: moments.len(),
        is_solid,
    };
    shelf.put(order.print, about, &unfinished.0)
}

/// Сколько занимает кадр каждого из кусков, если рисовать его вживую. `found` получает кусок и время.
pub fn weigh_parts(
    gpu: &Gpu,
    timeline: &Timeline,
    parts: &[i64],
    size: PixelSize,
    cancel: &AtomicBool,
    found: &mut dyn FnMut(i64, Duration),
) -> Result<()> {
    gpu.set_profiling(true);
    let grid = StackGrid::of(timeline);
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    for part in parts {
        let moments = grid.moments(*part, timeline.duration);
        // Середина куска: у краёв бывают затемнения и переходы.
        let start = moments.len().saturating_sub(WEIGHED) / 2;
        let mut costs = Vec::with_capacity(WEIGHED);
        for at in moments.iter().skip(start).take(WEIGHED) {
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            costs.push(cost_of(gpu, &mut renderer, timeline, *at, size)?);
        }
        let warming = WARMING.min(costs.len().saturating_sub(1));
        let steady = costs.split_off(warming);
        if let Some(cost) = middle(steady) {
            found(*part, cost);
        }
    }
    Ok(())
}

/// Цена одного кадра: то из двух, что дольше, — подготовка с декодированием или видеокарта. Когда
/// кадры идут подряд, эти работы перекрываются.
fn cost_of(
    gpu: &Gpu,
    renderer: &mut FrameRenderer,
    timeline: &Timeline,
    at: MediaTime,
    size: PixelSize,
) -> Result<Duration> {
    drop(gpu.take_timings());
    let started = Instant::now();
    let canvas = renderer.canvas_frame(timeline, at, size)?;
    let prepared = started.elapsed();
    gpu.wait(canvas.submission, PATIENCE)?;
    let timings = gpu.take_timings();
    let spans = timings.iter().flat_map(|timing| &timing.spans);
    let drawn = spans.map(|span| span.milliseconds).sum::<f64>() / 1000.0;
    Ok(prepared.max(Duration::from_secs_f64(drawn)))
}

fn middle(mut costs: Vec<Duration>) -> Option<Duration> {
    costs.sort_unstable();
    costs.get(costs.len() / 2).copied()
}

/// Смотрит, закрыт ли кадр целиком.
struct SolidEye {
    shader: ComputePipeline,
    tiles: [u32; 2],
    thinnest: Buffer,
}

impl SolidEye {
    fn new(gpu: &Gpu, size: PixelSize) -> Result<Self> {
        let tiles = [size.width, size.height].map(|side| side.div_ceil(TILE));
        let wgsl = format!(
            "const SIDE = {TILE}u;\n{}",
            include_str!("shaders/solid.wgsl")
        );
        let spec = ComputeSpec {
            label: "stacks/solid",
            wgsl: &wgsl,
            entry: "main",
        };
        let numbers = u64::from(tiles[0]) * u64::from(tiles[1]);
        Ok(Self {
            shader: gpu.create_compute_pipeline(&spec)?,
            tiles,
            thinnest: gpu.create_storage(Purpose::Table, numbers * 4)?,
        })
    }

    fn sees_solid(&mut self, gpu: &Gpu, picture: &Texture) -> Result<bool> {
        let mut recorder = gpu.recorder()?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.shader,
            textures: &[picture],
            buffers: &[&self.thinnest],
            parameters: bytemuck::cast_slice(&self.tiles),
            groups: [self.tiles[0].div_ceil(8), self.tiles[1].div_ceil(8), 1],
        })?;
        let whole = Slice {
            buffer: &self.thinnest,
            offset: 0,
        };
        let bytes = u64::from(self.tiles[0]) * u64::from(self.tiles[1]) * 4;
        let download = recorder.download(whole, bytes)?;
        let submission = recorder.submit()?;
        let numbers = download.read(gpu, submission, PATIENCE)?;
        let mut numbers = numbers.as_chunks::<4>().0.iter();
        Ok(numbers.all(|number| f32::from_le_bytes(*number) >= SOLID))
    }
}
