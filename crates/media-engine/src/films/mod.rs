//! Готовые кадры на диске: картинка, которую долго считать, один раз записывается обычным видео и
//! дальше читается так же, как любой файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, как и экспорт. Причина описана в
//! [`crate::export`].
use crate::{
    error::Result,
    export::{Step, UnfinishedFile, muxer::Muxer, video::VideoTrack},
    render::{FrameRenderer, RenderPace},
    time::{FrameRate, MediaTime},
    timeline::PixelSize,
};
use gpu::{Gpu, Texture};
use std::path::Path;

mod format;
mod processor;
mod recipe;
#[cfg(test)]
pub(crate) mod tests;
mod trial;

pub use format::{FilmFormat, FilmQuality, FilmStyle};
pub use processor::{ProcessorCoder, processor_coders, usual_options};
pub use recipe::{FilmCoder, FilmRate, FilmRecipe};
pub use trial::{FilmTrial, Judged, try_format, try_recipe};

use processor::ProcessorTrack;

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

/// Дорожка ролика: её ведёт либо видеоблок, либо процессор.
enum Track {
    Card(VideoTrack),
    Processor(Box<ProcessorTrack>),
}

/// Пишет картинки одну за другой. Пока файл не дописан, под своим именем его нет.
pub(crate) struct FilmWriter {
    renderer: FrameRenderer,
    muxer: Muxer,
    track: Track,
    file: UnfinishedFile,
    written: usize,
}

/// Куда ложатся кадры куска. Настоящий ролик пишет [`FilmWriter`], а проверкам кодер видеокарты недоступен.
pub(crate) trait Film {
    fn add(&mut self, picture: &Texture) -> Result<()>;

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

    fn finish_in_steps(self: Box<Self>, step: Step<'_>) -> Result<()> {
        Self::finish_in_steps(*self, step)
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
        crate::ff::ensure_initialized()?;
        let file = UnfinishedFile::new(path)?;
        let (muxer, track) = match &recipe.coder {
            FilmCoder::Card(format) => {
                let plan = recipe.card_plan(*format, size, source_rate, FRAME_RATE);
                let mut muxer = Muxer::create(&file.way_in(), plan.container, path)?;
                let track = VideoTrack::open(&mut muxer, &plan)?;
                (muxer, Track::Card(track))
            }
            FilmCoder::Processor(name) => {
                let container = ProcessorTrack::container(name)?;
                let mut muxer = Muxer::create(&file.way_in(), container, path)?;
                let track =
                    ProcessorTrack::open(&mut muxer, name, recipe, size, source_rate, FRAME_RATE)?;
                (muxer, Track::Processor(Box::new(track)))
            }
        };
        Ok(Self {
            renderer: FrameRenderer::new(gpu, RenderPace::Offline),
            muxer,
            track,
            file,
            written: 0,
        })
    }

    pub(crate) fn add(&mut self, picture: &Texture) -> Result<()> {
        let index = self.written as i64;
        match &mut self.track {
            Track::Card(track) => {
                let surface = track.draw(&mut self.renderer, picture)?;
                track.encode(&mut self.muxer, surface, index)?;
            }
            Track::Processor(track) => {
                track.add(&mut self.muxer, &mut self.renderer, picture, index)?;
            }
        }
        self.written += 1;
        Ok(())
    }

    /// Дописывает файл и ставит его на место.
    pub(crate) fn finish(self) -> Result<()> {
        self.finish_in_steps(&mut || Ok(()))
    }

    /// То же, а после каждого дописанного кадра зовёт `step`.
    pub(crate) fn finish_in_steps(mut self, step: Step<'_>) -> Result<()> {
        match &mut self.track {
            Track::Card(track) => track.finish_in_steps(&mut self.muxer, step)?,
            Track::Processor(track) => track.finish(&mut self.muxer, step)?,
        }
        self.muxer.finish()?;
        self.file.publish()
    }
}
