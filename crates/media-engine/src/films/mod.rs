//! Готовые кадры на диске: картинка, которую долго считать, один раз записывается обычным видео и
//! дальше читается так же, как любой файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, как и экспорт. Причина описана в
//! [`crate::export`].
use crate::{
    error::Result,
    export::Step,
    time::{FrameRate, MediaTime},
    timeline::PixelSize,
};
use gpu::{Gpu, Texture};
use serde::{Deserialize, Serialize};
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
pub use trial::{FilmTrial, Judged, try_format, try_recipe};

pub(crate) use roll::FilmRoll;

/// Кадры лежат ровно, через одинаковое время, а настоящее время каждого знает тот, кто их записал.
/// Поэтому ролик с неровными кадрами ничего не теряет.
const FRAME_RATE: FrameRate = FrameRate {
    numerator: 30,
    denominator: 1,
};

/// Та же частота одним числом.
pub(crate) const STEADY_RATE: f64 = FRAME_RATE.numerator as f64 / FRAME_RATE.denominator as f64;

/// Момент файла, в который точно виден кадр номер `index`.
pub(crate) fn film_moment(index: usize) -> MediaTime {
    let [start, end] = [0, 1].map(|next| FRAME_RATE.frame_start(index as i64 + next));
    MediaTime::from_ticks(i64::midpoint(start.ticks(), end.ticks()))
}

/// В какой матрице лежит цвет своего ролика. Её помнят рядом с роликом, а пометке внутри не верят: декодеры VP8, SpeedHQ и JPEG называют BT.601 всегда, а прежние копии в них лежат в BT.709.
///
/// По умолчанию — BT.709: так записаны ролики, про которые ничего не сказано.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FilmMatrix {
    #[default]
    Bt709,
    Bt601,
}

/// Пишет картинки одну за другой в один файл. Пока он не дописан, под своим именем его нет.
pub(crate) struct FilmWriter(FilmRoll);

/// Куда ложатся кадры куска. Настоящий ролик пишет [`FilmWriter`], а проверкам кодер видеокарты недоступен.
pub(crate) trait Film {
    fn add(&mut self, picture: &Texture) -> Result<()>;

    /// Как лёг цвет. Без этого ролик верно не прочесть.
    fn matrix(&self) -> FilmMatrix;

    fn finish(self: Box<Self>) -> Result<()> {
        self.finish_in_steps(&mut || Ok(()))
    }

    /// Дописывает ролик и после каждого кадра, который отдал кодер, зовёт `step`: у медленного кодера впереди бывает почти вся работа. Ошибка обрывает запись.
    fn finish_in_steps(self: Box<Self>, step: Step<'_>) -> Result<()>;
}

/// Начинает ролик кадров такого размера. Последнее число — сколько кадров в секунде исходника.
pub(crate) type OpenFilm<'a> = &'a dyn Fn(&Path, PixelSize, f64) -> Result<Box<dyn Film>>;

impl Film for FilmWriter {
    fn add(&mut self, picture: &Texture) -> Result<()> {
        Self::add(self, picture)
    }

    fn matrix(&self) -> FilmMatrix {
        self.0.matrix()
    }

    fn finish_in_steps(self: Box<Self>, step: Step<'_>) -> Result<()> {
        Self::finish_in_steps(*self, step)
    }
}

impl FilmWriter {
    /// Стороны `size` чётные. `source_rate` — сколько кадров в секунде исходника: по ней считается битрейт.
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

    /// То же для проверок: видеоблока у программной видеокарты нет, и картинки читает и жмёт процессор.
    #[cfg(test)]
    pub(crate) fn create_plain(
        gpu: Gpu,
        path: &Path,
        size: PixelSize,
        coder: (&str, &FilmRecipe),
    ) -> Result<Self> {
        let mut roll = FilmRoll::plain_by(gpu, size, coder)?;
        roll.begin(path)?;
        Ok(Self(roll))
    }

    pub(crate) fn add(&mut self, picture: &Texture) -> Result<()> {
        self.0.add(picture)
    }

    /// Дописывает файл и ставит его на место, а после каждого дописанного кадра зовёт `step`.
    pub(crate) fn finish_in_steps(self, step: Step<'_>) -> Result<()> {
        self.0.finish_in_steps(step)
    }
}
