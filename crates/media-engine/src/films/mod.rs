//! Готовые кадры на диске: картинка, которую долго считать, один раз записывается обычным видео и
//! дальше читается так же, как любой файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, как и экспорт. Причина описана в
//! [`crate::export`].
use crate::{
    error::Result,
    time::{FrameRate, MediaTime},
    timeline::PixelSize,
};
use gpu::{Gpu, Texture};
use std::path::Path;

mod format;
mod processor;
mod recipe;
mod roll;
#[cfg(test)]
pub(crate) mod tests;
mod trial;

pub use format::{FilmFormat, FilmQuality, FilmStyle};
pub use processor::{ProcessorCoder, processor_coders, usual_options};
pub use recipe::{FilmCoder, FilmRate, FilmRecipe};
pub use trial::{FilmTrial, try_format, try_recipe};

pub(crate) use roll::FilmRoll;

/// Кадры лежат ровно, через одинаковое время, а настоящее время каждого знает тот, кто их записал.
/// Поэтому ролик с неровными кадрами ничего не теряет.
const FRAME_RATE: FrameRate = FrameRate {
    numerator: 30,
    denominator: 1,
};

/// Момент файла, в который точно виден кадр номер `index`.
pub(crate) fn film_moment(index: usize) -> MediaTime {
    let [start, end] = [0, 1].map(|next| FRAME_RATE.frame_start(index as i64 + next));
    MediaTime::from_ticks(i64::midpoint(start.ticks(), end.ticks()))
}

/// Пишет картинки одну за другой в один файл. Пока он не дописан, под своим именем его нет.
pub(crate) struct FilmWriter(FilmRoll);

/// Куда ложатся кадры куска. Настоящий ролик пишет [`FilmWriter`], а проверкам кодер видеокарты недоступен.
pub(crate) trait Film {
    fn add(&mut self, picture: &Texture) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

/// Начинает ролик кадров такого размера. Последнее число — сколько кадров в секунде исходника.
pub(crate) type OpenFilm<'a> = &'a dyn Fn(&Path, PixelSize, f64) -> Result<Box<dyn Film>>;

impl Film for FilmWriter {
    fn add(&mut self, picture: &Texture) -> Result<()> {
        Self::add(self, picture)
    }

    fn finish(self: Box<Self>) -> Result<()> {
        Self::finish(*self)
    }
}

impl FilmWriter {
    /// Стороны `size` чётные.
    pub(crate) fn create(gpu: Gpu, path: &Path, size: PixelSize, style: FilmStyle) -> Result<Self> {
        let source_rate = f64::from(FRAME_RATE.numerator) / f64::from(FRAME_RATE.denominator);
        Self::create_by(gpu, path, size, &style.into(), source_rate)
    }

    /// То же по полному описанию. `source_rate` — сколько кадров в секунде исходника: по ней
    /// считается битрейт.
    pub(crate) fn create_by(
        gpu: Gpu,
        path: &Path,
        size: PixelSize,
        recipe: &FilmRecipe,
        source_rate: f64,
    ) -> Result<Self> {
        let mut roll = FilmRoll::open(gpu, size, recipe, source_rate)?;
        roll.begin(path)?;
        Ok(Self(roll))
    }

    pub(crate) fn add(&mut self, picture: &Texture) -> Result<()> {
        self.0.add(picture)
    }

    /// Дописывает файл и ставит его на место.
    pub(crate) fn finish(self) -> Result<()> {
        self.0.finish()
    }
}
