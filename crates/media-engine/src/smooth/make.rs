//! Рисует недостающие кадры и пишет их в ролик.
//!
//! ВНИМАНИЕ: только в отдельном свежем процессе, один кусок на процесс: здесь работает кодер видеокарты, см.
//! [`crate::films`].
use super::{
    SmoothPart, SmoothShelf, Wanted,
    shelf::{About, FILM, Filled},
    smear::Smear,
    strip::{Spot, Strip},
};
use crate::{
    error::{EngineError, Result},
    films::{FilmRecipe, FilmWriter},
    time::MediaTime,
    timeline::PixelSize,
};
use gpu::{Gpu, Submission, Texture};
use neural::{
    Neural, Urgency,
    between::{Drawn, Inbetweener},
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Дольше исправная видеокарта один кадр не рисует.
const PATIENCE: Duration = Duration::from_secs(60);
/// Крупнее этого готовые кадры не бывают: дальше кодеры видеокарт отказываются.
const LONGEST_SIDE: u32 = 3840;
/// Столько кадров смаза приходится на кадр файла. Чаще незачем: у снятого кадра есть и свой смаз.
const SAMPLES_PER_FRAME: f64 = 4.0;

/// По этой частоте кодер считает битрейт. Кадры ролика стоят не по времени, поэтому она условная.
const FRAME_RATE: f64 = 30.0;

/// Папка недописанного куска: после сбоя или отмены её не остаётся.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("Недописанные плавные кадры не убраны: {error}");
        }
    }
}

/// Рисует кадры куска и кладёт их на полку.
pub fn make_smooth(
    gpu: &Gpu,
    neural: &Neural,
    shelf: &SmoothShelf,
    part: &SmoothPart,
    recipe: &FilmRecipe,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let open = |path: &Path, size| -> Result<Box<dyn Film>> {
        let writer = FilmWriter::create_by(gpu.clone(), path, size, recipe, FRAME_RATE)?;
        Ok(Box::new(writer))
    };
    paint_part(gpu, neural, shelf, part, &open, cancel, progress)
}

/// Куда ложатся нарисованные кадры.
pub(super) trait Film {
    fn add(&mut self, picture: &Texture) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

/// Начинает ролик кадров такого размера.
type OpenFilm<'a> = &'a dyn Fn(&Path, PixelSize) -> Result<Box<dyn Film>>;

impl Film for FilmWriter {
    fn add(&mut self, picture: &Texture) -> Result<()> {
        Self::add(self, picture)
    }

    fn finish(self: Box<Self>) -> Result<()> {
        Self::finish(*self)
    }
}

/// То же, но чем писать ролик, решает `open`: проверкам кодер видеокарты недоступен.
pub(super) fn paint_part(
    gpu: &Gpu,
    neural: &Neural,
    shelf: &SmoothShelf,
    part: &SmoothPart,
    open: OpenFilm<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let Some(target) = shelf.home_of(part) else {
        return Err(EngineError::SourceMissing(part.source.clone()));
    };
    if target.is_dir() {
        return Ok(());
    }
    let unfinished = Unfinished(target.with_extension(format!("{}.part", std::process::id())));
    std::fs::create_dir_all(&unfinished.0).map_err(|error| EngineError::Output {
        path: target,
        reason: error.to_string(),
    })?;
    // Файл читается подряд, а затвор на обратном ходу смотрит назад.
    let mut order = part.frames.clone();
    order.sort_by_key(|wanted| wanted.opens());
    let first = order.first().ok_or(EngineError::NothingToTrack)?;
    // Читатель открыт раньше кодера и закрывается последним: иначе видеоблок виснет.
    let strip = Strip::open(gpu, &part.source, part.look, first.opens(), LONGEST_SIDE)?;
    let mut artist = Artist {
        gpu: gpu.clone(),
        neural: neural.clone(),
        strip,
        between: None,
        smear: None,
        part,
    };
    // Если рисовать нечего, ролика и нет.
    let mut film: Option<Box<dyn Film>> = None;
    let mut drawn = 0;
    let mut frames = Vec::with_capacity(order.len());
    for (done, wanted) in order.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        progress(done as f32 / order.len() as f32);
        let filled = match artist.paint(*wanted)? {
            Painted::Real(from) => Filled::Real(from.ticks()),
            Painted::Drawn(picture) => {
                let film = match &mut film {
                    Some(film) => film,
                    None => film.insert(open(&unfinished.0.join(FILM), artist.strip.size())?),
                };
                film.add(&picture)?;
                drawn += 1;
                Filled::Drawn(drawn - 1)
            }
        };
        frames.push((*wanted, filled));
    }
    if let Some(film) = film {
        film.finish()?;
    }
    let about = About {
        original: artist.strip.original(),
        frames,
    };
    drop(artist);
    shelf.put(part, &about, &unfinished.0)
}

enum Painted {
    Real(MediaTime),
    Drawn(Texture),
}

/// Тот, кто рисует. Сеть собирается, только когда без неё не обойтись.
struct Artist<'a> {
    gpu: Gpu,
    neural: Neural,
    strip: Strip,
    between: Option<Inbetweener>,
    smear: Option<Smear>,
    part: &'a SmoothPart,
}

impl Artist<'_> {
    fn paint(&mut self, wanted: Wanted) -> Result<Painted> {
        if wanted.is_smeared() {
            return self.smeared(wanted).map(Painted::Drawn);
        }
        Ok(match self.strip.spot(wanted.at(), wanted.step, 0.0)? {
            Spot::Real(from, _) => Painted::Real(from),
            Spot::Between(pair, share) => {
                let drawn = self.draw(&pair, share)?;
                self.gpu.wait(drawn.ready, PATIENCE)?;
                Painted::Drawn(drawn.picture)
            }
        })
    }

    /// Складывает всё, что видел открытый затвор.
    fn smeared(&mut self, wanted: Wanted) -> Result<Texture> {
        self.strip.reach(wanted.opens())?;
        let own = self.strip.spacing().max(1);
        // Сколько кадров файла пролетает, пока затвор открыт.
        let passed = wanted.open.abs() as f64 / own as f64;
        let most = self.part.look.samples.max(2);
        let count = (passed * SAMPLES_PER_FRAME)
            .ceil()
            .clamp(2.0, f64::from(most)) as i64;
        // Кадров хватает и без сети, когда их пролетает больше, чем складывают.
        let gap = passed / count as f64;
        let snap = if gap >= 0.5 { 0.5 } else { 0.0 };
        let mut moments: Vec<i64> = (0..count)
            .map(|number| wanted.at + wanted.open * (2 * number + 1) / (2 * count))
            .collect();
        moments.sort_unstable();
        let mut pictures = Vec::with_capacity(moments.len());
        let mut after: Vec<Submission> = Vec::new();
        for at in moments {
            let at = MediaTime::from_ticks(at.max(0));
            pictures.push(match self.strip.spot(at, 0, snap)? {
                Spot::Real(_, picture) => picture,
                Spot::Between(pair, share) => {
                    let drawn = self.draw(&pair, share)?;
                    after.push(drawn.ready);
                    drawn.picture
                }
            });
        }
        let smear = match &mut self.smear {
            Some(smear) => smear,
            None => {
                let (size, original) = (self.strip.size(), self.strip.original());
                self.smear.insert(Smear::new(&self.gpu, size, original)?)
            }
        };
        smear.mix(&pictures, &after)
    }

    fn draw(&mut self, [first, second]: &[Texture; 2], share: f32) -> Result<Drawn> {
        let between = match &self.between {
            Some(between) => between,
            None => {
                let size = self.strip.size().into();
                let look = self.part.look.longest;
                self.between
                    .insert(Inbetweener::open(self.neural.clone(), size, look)?)
            }
        };
        let ticket = between.draw(Urgency::Background, [first, second], share)?;
        let drawn = ticket.wait(PATIENCE).ok_or_else(|| {
            EngineError::InvalidRequest("видеокарта не успела нарисовать кадр".into())
        })?;
        Ok(drawn?)
    }
}
