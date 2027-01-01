//! Пишет копию куска файла, успокоенную по соседним кадрам. Чистый материал — это сам файл, успокоенный так; а детали
//! сначала дорисовывает сеть, и дрожь между её кадрами убирают тем же способом.
//!
//! ВНИМАНИЕ: только в отдельном свежем процессе, один кусок на процесс: здесь работает кодер видеокарты, см.
//! [`crate::films`].
use super::{
    CleanPart, CleanShelf, NoiseLook,
    cleaner::{Cleaner, Seen},
    curve::NoiseCurve,
};
use crate::{
    copies::{About, CopyLook, CopyPart, CopyShelf, FILM, Unfinished},
    error::{EngineError, Result},
    films::{Film, FilmRecipe, FilmWriter, OpenFilm},
    render::{FootageFrame, FrameRenderer, OriginalFrame, RenderPace, fitted},
    time::{MediaRange, MediaTime},
    timeline::PixelSize,
};
use gpu::{Buffer, Gpu, Texture};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Крупнее этого готовые кадры не бывают: дальше кодеры видеокарт отказываются.
pub(crate) const LONGEST_SIDE: u32 = 3840;
/// Частота кадров, если в куске кадр всего один.
const USUAL_RATE: f64 = 30.0;
/// Через столько кадров шум меряют заново: в помещении и на улице он разный.
const MEASURED_EVERY: usize = 8;
/// Насколько новый замер меняет прежний. Сила чистки обязана меняться плавно, иначе зерно мигает.
const NEWS: f32 = 0.35;

/// Как из кадра файла получается картинка копии.
pub(crate) trait Developer {
    /// Размер готовых кадров. `original` — размер кадра в файле.
    fn size(&self, original: PixelSize) -> PixelSize;

    /// Картинка кадра с числами, уложенными для копии. `renderer` читает файл.
    fn develop(
        &mut self,
        renderer: &mut FrameRenderer,
        frame: &FootageFrame,
        size: PixelSize,
    ) -> Result<Texture>;
}

/// Кадр как снят.
struct AsFilmed;

impl Developer for AsFilmed {
    fn size(&self, original: PixelSize) -> PixelSize {
        fitted(original, LONGEST_SIDE)
    }

    fn develop(
        &mut self,
        renderer: &mut FrameRenderer,
        frame: &FootageFrame,
        size: PixelSize,
    ) -> Result<Texture> {
        renderer.packed_picture(frame, size)
    }
}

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
pub(crate) fn clean_part(
    gpu: &Gpu,
    shelf: &CleanShelf,
    part: &CleanPart,
    open: OpenFilm<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let reach = part.look.limited().neighbours;
    print_part(
        gpu,
        (shelf, part),
        (&mut AsFilmed, reach),
        open,
        cancel,
        progress,
    )
}

/// Пишет кусок копии и кладёт его на полку. `reach` — по скольким соседям с каждой стороны успокаивать картинку, ноль
/// — не успокаивать.
pub(crate) fn print_part<L: CopyLook>(
    gpu: &Gpu,
    (shelf, part): (&CopyShelf<L>, &CopyPart<L>),
    (developer, reach): (&mut dyn Developer, u32),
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
    // По первому кадру узнают размер и частоту, и сразу за ним открывают кодер. Соседей читают уже потом: ради них открывают и закрывают готовые ролики, а после закрытого декодера кодер не открыть
    // (`ff::video_block`). Сам файл закрывается последним.
    let (mut ribbon, first) = Ribbon::open(gpu, &part.source, span, (developer, reach), progress)?;
    let film = unfinished.path().join(FILM);
    let mut writer = open(&film, ribbon.size, rate_of(&first))?;
    ribbon.unroll(first)?;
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
        let until = own.until;
        match until {
            None => break None,
            Some(next) if next >= span.end => break Some(next.ticks()),
            // Файл кончился: читатель удерживает последний кадр.
            Some(_) if !ribbon.step()? => break None,
            Some(_) => {}
        }
    };
    let matrix = writer.matrix();
    writer.finish()?;
    let about = About {
        original: ribbon.original,
        starts,
        end,
        matrix,
    };
    drop(ribbon);
    shelf.put(part, &about, unfinished.path())
}

/// Кадров в секунде исходника: по ней считается битрейт.
fn rate_of(frame: &FootageFrame) -> f64 {
    frame.until.map_or(USUAL_RATE, |until| {
        1.0 / until.saturating_sub(frame.from).as_secs_f64().max(1e-3)
    })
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
    source: &'a Path,
    developer: &'a mut dyn Developer,
    size: PixelSize,
    original: OriginalFrame,
    cleaner: Cleaner,
    seen: Vec<Seen>,
    shots: Vec<Shot>,
    own: usize,
    reach: usize,
    has_ended: bool,
    /// Сколько кадров уже проявлено.
    developed: u32,
    /// Кому рассказывать, как идут дела. Время уходит на проявку, а не на запись, поэтому считают проявленные кадры.
    progress: &'a mut dyn FnMut(f32),
    span: MediaRange,
}

impl<'a> Ribbon<'a> {
    fn open(
        gpu: &'a Gpu,
        source: &'a Path,
        span: MediaRange,
        (developer, reach): (&'a mut dyn Developer, u32),
        progress: &'a mut dyn FnMut(f32),
    ) -> Result<(Self, FootageFrame)> {
        let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
        // Кадр, который виден в начале куска, мог начаться раньше.
        let first = renderer.footage_frame(source, span.start)?;
        let Some(original) = first.original else {
            return Err(EngineError::InvalidRequest(
                "у файла есть прозрачность, а чистый материал её не хранит".into(),
            ));
        };
        let size = developer.size(original.size());
        // Без соседей чистить нечем, и картинка пройдёт как есть.
        let look = NoiseLook { neighbours: reach };
        let cleaner = Cleaner::new(gpu, size, look.limited())?;
        let ribbon = Self {
            gpu,
            renderer,
            source,
            developer,
            size,
            original,
            cleaner,
            seen: Vec::new(),
            shots: Vec::new(),
            own: 0,
            reach: reach as usize,
            has_ended: false,
            developed: 0,
            progress,
            span,
        };
        Ok((ribbon, first))
    }

    /// Проявляет кадр, с которого начинается кусок, вместе с соседями с обеих сторон.
    fn unroll(&mut self, first: FootageFrame) -> Result<()> {
        // Соседи нужны и до начала куска, а читается файл только вперёд.
        let own = first.from;
        let length = first.until.map_or(0, |until| until.ticks() - own.ticks());
        let before = own.ticks() - length * self.reach as i64;
        let before = MediaTime::from_ticks(before.max(0));
        let mut frame = if before < own {
            self.renderer.footage_frame(self.source, before)?
        } else {
            first
        };
        // До самого кадра, с которого начинается кусок.
        loop {
            let (from, next) = (frame.from, frame.until);
            self.take(&frame)?;
            let Some(next) = next.filter(|_| from < own) else {
                break;
            };
            frame = self.renderer.footage_frame(self.source, next)?;
            if frame.from <= from {
                break;
            }
        }
        self.own = self.shots.len() - 1;
        self.fill()
    }

    fn take(&mut self, frame: &FootageFrame) -> Result<()> {
        let picture = self
            .developer
            .develop(&mut self.renderer, frame, self.size)?;
        self.seen.push(self.cleaner.see(&picture)?);
        self.shots.push(Shot {
            from: frame.from,
            until: frame.until,
        });
        self.developed += 1;
        let length = frame.until.map_or(1.0 / USUAL_RATE, |until| {
            until.saturating_sub(frame.from).as_secs_f64().max(1e-3)
        });
        // Соседей проявляют и до куска, и после него.
        let whole = self.span.duration().as_secs_f64() / length + 2.0 * self.reach as f64;
        (self.progress)((f64::from(self.developed) / whole).min(1.0) as f32);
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
            let frame = self.renderer.footage_frame(self.source, next)?;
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

    /// Меряет шум возле своего кадра. `before` — что намерили раньше: оно и остаётся, если судить не по чему.
    fn measured(&self, before: Option<Noise>) -> Result<Option<Noise>> {
        if self.reach == 0 {
            return Ok(None);
        }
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

    fn cleaned(&self, noise: Option<&Noise>) -> Result<Texture> {
        match noise {
            Some(noise) => self.cleaner.clean(&self.seen, self.own, &noise.table),
            // Успокаивать не просили или судить не по чему: кадр один или слишком мелкий.
            None => Ok(self.seen[self.own].picture().clone()),
        }
    }
}
