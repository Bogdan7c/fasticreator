//! Запись куска копии и проверка, с трудом ли компьютер разбирает файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, один кусок на процесс: см.
//! [`crate::films`].
use super::{ProxyPart, ProxyShelf};
use crate::{
    copies::{About, FILM, Unfinished},
    course::{Course, Stopwatch},
    error::{EngineError, Result},
    films::{Film, FilmRecipe, FilmWriter, OpenFilm},
    render::{FootageFrame, FrameRenderer, RenderPace},
    time::MediaTime,
};
use gpu::Gpu;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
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

/// Пишет кусок копии и кладёт его на полку.
pub fn make_proxy(
    gpu: &Gpu,
    shelf: &ProxyShelf,
    part: &ProxyPart,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let open = |path: &Path, size, rate| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, recipe, rate)?;
        Ok(Box::new(writer))
    };
    proxy_part(gpu, (shelf, part), &open, cancel, progress)
}

/// То же, но чем писать ролик, решает `open`: проверкам кодер видеокарты недоступен.
pub(crate) fn proxy_part(
    gpu: &Gpu,
    (shelf, part): (&ProxyShelf, &ProxyPart),
    open: OpenFilm<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    if shelf.has(part) {
        return Ok(());
    }
    let Some(target) = shelf.folder_of(part) else {
        return Err(EngineError::SourceMissing(part.source.clone()));
    };
    let unfinished = Unfinished::beside(target)?;
    let span = part.span();
    // Читатель здесь один на весь кусок, и закрывается он последним: после закрытого декодера кодер не открыть (`ff::video_block`).
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    // Кадр, который виден в начале куска, мог начаться раньше. Он нужен и здесь: клип бывает
    // обрезан ровно по границе, и прежнего куска у него нет.
    let mut frame = renderer.footage_frame(&part.source, span.start)?;
    let Some(original) = frame.original else {
        return Err(EngineError::InvalidRequest(
            "у файла есть прозрачность, а лёгкая копия её не хранит".into(),
        ));
    };
    let size = part.look.of(original.size());
    let film = unfinished.path().join(FILM);
    let rate = frame.until.map_or(USUAL_RATE, |until| {
        1.0 / until.saturating_sub(frame.from).as_secs_f64().max(1e-3)
    });
    let mut writer = open(&film, size, rate)?;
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
    let matrix = writer.matrix();
    // Медленный кодер почти всю работу делает здесь: он копил кадры, а отдаёт их только теперь.
    writer.finish_in_steps(&mut || {
        progress(1.0);
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    })?;
    let about = About {
        original,
        starts,
        end,
        matrix,
    };
    shelf.put(part, &about, unfinished.path())
}

/// Сколько занимает кадр файла, если читать их подряд с момента `from`. `None` —
/// файл слишком короткий, чтобы судить. `progress` зовут на каждом кадре: пока он не вернётся, замер стоит, и это время кадру не приписывают.
pub fn file_pace(
    gpu: &Gpu,
    source: &Path,
    from: MediaTime,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<Option<FilePace>> {
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let mut frame = renderer.footage_frame(source, from)?;
    // Прозрачность копия не хранит: таким файлам остаётся оригинал.
    if frame.original.is_none() {
        return Ok(None);
    }
    let mut best: Option<FilePace> = None;
    let all = WARMING + WEIGHED * RUNS;
    let mut course = Course::new(all, cancel, progress);
    let mut run = Run::from(&frame, &course);
    for number in 1..=all {
        course.step()?;
        let Some(next) = frame.until else { break };
        let last = frame.from;
        frame = renderer.footage_frame(source, next)?;
        if frame.from <= last {
            break;
        }
        run.frames += 1;
        if number == WARMING {
            run = Run::from(&frame, &course);
        } else if number > WARMING && run.frames == WEIGHED {
            let pace = run.pace(&frame, &course);
            best = Some(best.map_or(pace, |best| best.min(pace)));
            run = Run::from(&frame, &course);
        }
    }
    // У ролика короче замера верят тому, что успели.
    if best.is_none() && run.frames >= FEWEST {
        best = Some(run.pace(&frame, &course));
    }
    Ok(best)
}

/// Несколько кадров подряд.
struct Run {
    watch: Stopwatch,
    from: MediaTime,
    frames: usize,
}

impl Run {
    fn from(frame: &FootageFrame, course: &Course<'_>) -> Self {
        Self {
            watch: course.watch(),
            from: frame.from,
            frames: 0,
        }
    }

    fn pace(&self, last: &FootageFrame, course: &Course<'_>) -> FilePace {
        let frames = self.frames.max(1) as u32;
        let length = last.from.saturating_sub(self.from).as_secs_f64();
        FilePace {
            takes: self.watch.worked(course) / frames,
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
