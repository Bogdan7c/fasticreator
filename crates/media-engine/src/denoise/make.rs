//! Чистит кусок файла и пишет его в ролик.
//!
//! ВНИМАНИЕ: только в отдельном свежем процессе, один кусок на процесс: здесь работает кодер видеокарты, см.
//! [`crate::films`].
use super::{
    CleanPart, CleanShelf,
    cleaner::{Cleaner, Seen},
    curve::NoiseCurve,
};
use crate::{
    copies::{About, FILM, Unfinished},
    error::{EngineError, Result},
    films::{Film, FilmRecipe, FilmWriter, OpenFilm},
    render::{FootageFrame, FrameRenderer, OriginalFrame, RenderPace, fitted},
    time::MediaTime,
    timeline::PixelSize,
};
use gpu::{Buffer, Gpu};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Крупнее этого готовые кадры не бывают: дальше кодеры видеокарт отказываются.
const LONGEST_SIDE: u32 = 3840;
/// Частота кадров, если в куске кадр всего один.
const USUAL_RATE: f64 = 30.0;
/// Через столько кадров шум меряют заново: в помещении и на улице он разный.
const MEASURED_EVERY: usize = 8;
/// Насколько новый замер меняет прежний. Сила чистки обязана меняться плавно, иначе зерно мигает.
const NEWS: f32 = 0.35;

/// Чистит кусок файла и кладёт его на полку.
pub fn make_clean(
    gpu: &Gpu,
    shelf: &CleanShelf,
    part: &CleanPart,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let open = |path: &Path, size, rate| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, recipe, rate)?;
        Ok(Box::new(writer))
    };
    clean_part(gpu, shelf, part, &open, cancel, progress)
}

/// То же, но чем писать ролик, решает `open`: проверкам кодер видеокарты недоступен.
pub(super) fn clean_part(
    gpu: &Gpu,
    shelf: &CleanShelf,
    part: &CleanPart,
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
    // Читатель открыт раньше кодера и закрывается последним: иначе видеоблок виснет.
    let mut ribbon = Ribbon::open(gpu, part)?;
    let film = unfinished.path().join(FILM);
    let mut writer = open(&film, ribbon.size, ribbon.rate())?;
    let mut noise = None;
    let mut starts = Vec::new();
    let end = loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        if starts.len().is_multiple_of(MEASURED_EVERY) {
            noise = ribbon.measured(noise)?;
        }
        writer.add(&ribbon.cleaned(noise.as_ref())?)?;
        let own = ribbon.own();
        starts.push(own.from.ticks());
        let passed = own.from.max(span.start).saturating_sub(span.start);
        let share = passed.as_secs_f64() / span.duration().as_secs_f64();
        progress(share.clamp(0.0, 1.0) as f32);
        let until = own.until;
        match until {
            None => break None,
            Some(next) if next >= span.end => break Some(next.ticks()),
            // Файл кончился: читатель удерживает последний кадр.
            Some(_) if !ribbon.step()? => break None,
            Some(_) => {}
        }
    };
    writer.finish()?;
    let about = About {
        original: ribbon.original,
        starts,
        end,
    };
    drop(ribbon);
    shelf.put(part, &about, unfinished.path())
}

/// Сколько шума, и то же для шейдеров.
struct Noise {
    curve: NoiseCurve,
    table: Buffer,
}

/// Кадр ленты.
struct Shot {
    from: MediaTime,
    until: Option<MediaTime>,
}

/// Кадры файла подряд: тот, который чистят, и его соседи с обеих сторон.
struct Ribbon<'a> {
    gpu: &'a Gpu,
    renderer: FrameRenderer,
    part: &'a CleanPart,
    size: PixelSize,
    original: OriginalFrame,
    cleaner: Cleaner,
    seen: Vec<Seen>,
    shots: Vec<Shot>,
    own: usize,
    reach: usize,
    has_ended: bool,
}

impl<'a> Ribbon<'a> {
    fn open(gpu: &'a Gpu, part: &'a CleanPart) -> Result<Self> {
        let start = part.span().start;
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        // Кадр, который виден в начале куска, мог начаться раньше.
        let first = renderer.footage_frame(&part.source, start)?;
        let Some(original) = first.original else {
            return Err(EngineError::InvalidRequest(
                "у файла есть прозрачность, а чистый материал её не хранит".into(),
            ));
        };
        let reach = part.look.limited().neighbours as usize;
        // Соседи нужны и до начала куска, а читается файл только вперёд.
        let own = first.from;
        let length = first.until.map_or(0, |until| until.ticks() - own.ticks());
        let before = own.ticks() - length * reach as i64;
        let before = MediaTime::from_ticks(before.max(0));
        let mut frame = if before < own {
            renderer.footage_frame(&part.source, before)?
        } else {
            first
        };
        let size = fitted(original.size(), LONGEST_SIDE);
        let cleaner = Cleaner::new(gpu, size, part.look)?;
        let mut ribbon = Self {
            gpu,
            renderer,
            part,
            size,
            original,
            cleaner,
            seen: Vec::new(),
            shots: Vec::new(),
            own: 0,
            reach,
            has_ended: false,
        };
        // До самого кадра, с которого начинается кусок.
        loop {
            let (from, next) = (frame.from, frame.until);
            ribbon.take(&frame)?;
            let Some(next) = next.filter(|_| from < own) else {
                break;
            };
            frame = ribbon.renderer.footage_frame(&part.source, next)?;
            if frame.from <= from {
                break;
            }
        }
        ribbon.own = ribbon.shots.len() - 1;
        ribbon.fill()?;
        Ok(ribbon)
    }

    fn take(&mut self, frame: &FootageFrame) -> Result<()> {
        let picture = self.renderer.packed_picture(frame, self.size)?;
        self.seen.push(self.cleaner.see(&picture)?);
        self.shots.push(Shot {
            from: frame.from,
            until: frame.until,
        });
        Ok(())
    }

    /// Дочитывает соседей впереди и отпускает тех, кто остался далеко позади.
    fn fill(&mut self) -> Result<()> {
        let old = self.own.saturating_sub(self.reach);
        self.seen.drain(..old);
        self.shots.drain(..old);
        self.own -= old;
        while !self.has_ended && self.shots.len() <= self.own + self.reach {
            let last = self.shots.last().map(|shot| (shot.from, shot.until));
            let Some((from, Some(next))) = last else {
                self.has_ended = true;
                break;
            };
            let frame = self.renderer.footage_frame(&self.part.source, next)?;
            if frame.from <= from {
                self.has_ended = true;
                break;
            }
            self.take(&frame)?;
        }
        Ok(())
    }

    /// Переходит к следующему кадру. Отвечает, есть ли он.
    fn step(&mut self) -> Result<bool> {
        if self.own + 1 >= self.shots.len() {
            return Ok(false);
        }
        self.own += 1;
        self.fill()?;
        Ok(true)
    }

    fn own(&self) -> &Shot {
        &self.shots[self.own]
    }

    /// Кадров в секунде исходника: по ней считается битрейт.
    fn rate(&self) -> f64 {
        let own = self.own();
        own.until.map_or(USUAL_RATE, |until| {
            1.0 / until.saturating_sub(own.from).as_secs_f64().max(1e-3)
        })
    }

    /// Меряет шум возле своего кадра. `before` — что намерили раньше: оно и остаётся, если судить не по чему.
    fn measured(&self, before: Option<Noise>) -> Result<Option<Noise>> {
        let mut found: Option<NoiseCurve> = None;
        // Если между одной парой кадров стоит склейка, вторая пара её не видит, и разница у неё меньше.
        for first in [self.own.checked_sub(1), Some(self.own)] {
            let pair =
                first.and_then(|first| Some([self.seen.get(first)?, self.seen.get(first + 1)?]));
            let Some([own, next]) = pair else { continue };
            let Some(curve) = NoiseCurve::of(&self.cleaner.measure(own, next)?) else {
                continue;
            };
            found = Some(match found {
                Some(known) if known.strength() <= curve.strength() => known,
                _ => curve,
            });
        }
        let Some(found) = found else {
            return Ok(before);
        };
        let curve = before.map_or(found.clone(), |before| before.curve.towards(&found, NEWS));
        let table = curve.upload(self.gpu)?;
        Ok(Some(Noise { curve, table }))
    }

    fn cleaned(&self, noise: Option<&Noise>) -> Result<gpu::Texture> {
        match noise {
            Some(noise) => self.cleaner.clean(&self.seen, self.own, &noise.table),
            // Судить о шуме не по чему: кадр один или слишком мелкий.
            None => Ok(self.seen[self.own].picture().clone()),
        }
    }
}
