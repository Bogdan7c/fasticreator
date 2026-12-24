//! Запись куска копии и проверка, с трудом ли компьютер разбирает файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, один кусок на процесс: см.
//! [`crate::films`].
use super::{
    ProxyPart, ProxyShelf,
    shelf::{About, FILM},
};
use crate::{
    error::{EngineError, Result},
    films::{FilmRecipe, FilmWriter},
    render::{FootageFrame, FrameRenderer, RenderPace},
    time::MediaTime,
};
use gpu::Gpu;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Как мерить, а не что выбирать, поэтому это не настройки. Первые кадры не считаются: декодер отдаёт
/// их из запаса, и по ним любой файл кажется лёгким.
const WARMING: usize = 12;
/// Столько кадров в одном замере и столько замеров подряд. Верят самому быстрому: чужая работа на
/// той же видеокарте может только замедлить.
const WEIGHED: usize = 12;
const RUNS: usize = 3;
/// По меньшему числу кадров судить нельзя.
const FEWEST: usize = 4;
/// Частота кадров, если в куске кадр всего один.
const USUAL_RATE: f64 = 30.0;

/// Папка недописанного куска: после сбоя или отмены её не остаётся.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("Недописанная копия не убрана: {error}");
        }
    }
}

/// Пишет кусок копии и кладёт его на полку.
pub fn make_proxy(
    gpu: &Gpu,
    shelf: &ProxyShelf,
    part: &ProxyPart,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if shelf.has(part) {
        return Ok(());
    }
    let Some(target) = shelf.folder_of(part) else {
        return Err(EngineError::SourceMissing(part.source.clone()));
    };
    let unfinished = Unfinished(target.with_extension(format!("{}.part", std::process::id())));
    std::fs::create_dir_all(&unfinished.0).map_err(|error| EngineError::Output {
        path: target,
        reason: error.to_string(),
    })?;
    let span = part.span();
    // Читатель открыт раньше кодера и закрывается последним: иначе видеоблок виснет.
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    // Кадр, который виден в начале куска, мог начаться раньше. Он нужен и здесь: клип бывает
    // обрезан ровно по границе, и прежнего куска у него нет.
    let mut frame = renderer.footage_frame(&part.source, span.start)?;
    let Some(original) = frame.original else {
        return Err(EngineError::InvalidRequest(
            "у файла есть прозрачность, а лёгкая копия её не хранит".into(),
        ));
    };
    let size = part.scale.of(original.size());
    let film = unfinished.0.join(FILM);
    let rate = frame.until.map_or(USUAL_RATE, |until| {
        1.0 / until.saturating_sub(frame.from).as_secs_f64().max(1e-3)
    });
    let mut writer = FilmWriter::create_by(gpu.clone(), &film, size, recipe, rate)?;
    let mut starts = Vec::new();
    let end = loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        writer.add(&renderer.packed_picture(&frame, size)?)?;
        starts.push(frame.from.ticks());
        let passed = frame.from.max(span.start).saturating_sub(span.start);
        let passed = passed.as_secs_f64();
        progress((passed / span.duration().as_secs_f64()).clamp(0.0, 1.0) as f32);
        let Some(next) = frame.until else { break None };
        if next >= span.end {
            break Some(next.ticks());
        }
        let last = frame.from;
        frame = renderer.footage_frame(&part.source, next)?;
        // Файл кончился: читатель удерживает последний кадр.
        if frame.from <= last {
            break None;
        }
    };
    writer.finish()?;
    let about = About {
        original,
        starts,
        end,
    };
    shelf.put(part, &about, &unfinished.0)
}

/// Сколько занимает кадр файла, если читать их подряд с момента `from`. `None` —
/// файл слишком короткий, чтобы судить.
pub fn file_pace(
    gpu: &Gpu,
    source: &Path,
    from: MediaTime,
    cancel: &AtomicBool,
) -> Result<Option<FilePace>> {
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let mut frame = renderer.footage_frame(source, from)?;
    // Прозрачность копия не хранит: таким файлам остаётся оригинал.
    if frame.original.is_none() {
        return Ok(None);
    }
    let mut best: Option<FilePace> = None;
    let mut run = Run::from(&frame);
    for number in 1..=WARMING + WEIGHED * RUNS {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let Some(next) = frame.until else { break };
        let last = frame.from;
        frame = renderer.footage_frame(source, next)?;
        if frame.from <= last {
            break;
        }
        run.frames += 1;
        if number == WARMING {
            run = Run::from(&frame);
        } else if number > WARMING && run.frames == WEIGHED {
            let pace = run.pace(&frame);
            best = Some(best.map_or(pace, |best| best.min(pace)));
            run = Run::from(&frame);
        }
    }
    // У ролика короче замера верят тому, что успели.
    if best.is_none() && run.frames >= FEWEST {
        best = Some(run.pace(&frame));
    }
    Ok(best)
}

/// Несколько кадров подряд.
struct Run {
    started: Instant,
    from: MediaTime,
    frames: usize,
}

impl Run {
    fn from(frame: &FootageFrame) -> Self {
        Self {
            started: Instant::now(),
            from: frame.from,
            frames: 0,
        }
    }

    fn pace(&self, last: &FootageFrame) -> FilePace {
        let frames = self.frames.max(1) as u32;
        let length = last.from.saturating_sub(self.from).as_secs_f64();
        FilePace {
            takes: self.started.elapsed() / frames,
            frame: Duration::from_secs_f64(length.max(0.0)) / frames,
        }
    }
}

/// Как файл читается.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FilePace {
    /// Сколько занимает разбор одного кадра.
    pub takes: Duration,
    /// Сколько кадр виден на обычной скорости.
    pub frame: Duration,
}
