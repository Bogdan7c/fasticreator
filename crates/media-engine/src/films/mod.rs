//! Готовые кадры на диске: картинка, которую долго считать, один раз записывается обычным видео и
//! дальше читается так же, как любой файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, как и экспорт. Причина описана в
//! [`crate::export`].
use crate::{
    error::Result,
    export::{UnfinishedFile, muxer::Muxer, video::VideoTrack},
    render::{FrameRenderer, RenderPace},
    time::{FrameRate, MediaTime},
    timeline::PixelSize,
};
use gpu::{Gpu, Texture};
use std::path::Path;

mod format;
#[cfg(test)]
mod tests;
mod trial;

pub use format::{FilmFormat, FilmQuality, FilmStyle};
pub use trial::{FilmTrial, try_format};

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

/// Пишет картинки одну за другой. Пока файл не дописан, под своим именем его нет.
pub(crate) struct FilmWriter {
    renderer: FrameRenderer,
    muxer: Muxer,
    track: VideoTrack,
    file: UnfinishedFile,
    written: usize,
}

impl FilmWriter {
    /// Стороны `size` чётные.
    pub(crate) fn create(gpu: Gpu, path: &Path, size: PixelSize, style: FilmStyle) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let plan = style.plan(size, FRAME_RATE);
        let file = UnfinishedFile::new(path)?;
        let mut muxer = Muxer::create(&file.temporary, plan.container, path)?;
        let track = VideoTrack::open(&mut muxer, &plan)?;
        Ok(Self {
            renderer: FrameRenderer::new(gpu, RenderPace::Offline),
            muxer,
            track,
            file,
            written: 0,
        })
    }

    pub(crate) fn add(&mut self, picture: &Texture) -> Result<()> {
        let surface = self.track.draw(&mut self.renderer, picture)?;
        self.track
            .encode(&mut self.muxer, surface, self.written as i64)?;
        self.written += 1;
        Ok(())
    }

    /// Дописывает файл и ставит его на место.
    pub(crate) fn finish(mut self) -> Result<()> {
        self.track.finish(&mut self.muxer)?;
        self.muxer.finish()?;
        self.file.publish()
    }
}
