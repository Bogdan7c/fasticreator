//! Готовые кадры на диске: картинка, которую долго считать, один раз записывается обычным видео и
//! дальше читается так же, как любой файл.
//!
//! ВНИМАНИЕ: писать можно только в отдельном свежем процессе, как и экспорт. Причина описана в
//! [`crate::export`].
use crate::{
    error::Result,
    export::{
        Container, UnfinishedFile, VideoCodec,
        muxer::Muxer,
        video::{Bits, KeyFrames, VideoPlan, VideoTrack},
    },
    ff::hardware::EncoderDepth,
    render::{FrameRenderer, RenderPace},
    time::{FrameRate, MediaTime},
    timeline::PixelSize,
};
use gpu::{Gpu, Texture};
use std::path::Path;

#[cfg(test)]
mod tests;

/// Кадры лежат ровно, через одинаковое время, а настоящее время каждого знает тот, кто их записал.
/// Поэтому ролик с неровными кадрами ничего не теряет.
const FRAME_RATE: FrameRate = FrameRate {
    numerator: 30,
    denominator: 1,
};

/// Насколько точно хранить картинку.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilmQuality {
    Compact,
    /// На глаз не отличить от исходного.
    #[default]
    Balanced,
    High,
}

impl FilmQuality {
    /// Числа из замера в `docs/render-cache.md`.
    const fn bits(self) -> Bits {
        Bits::Quality(match self {
            Self::Compact => 26,
            Self::Balanced => 20,
            Self::High => 16,
        })
    }
}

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
    pub(crate) fn create(
        gpu: Gpu,
        path: &Path,
        size: PixelSize,
        quality: FilmQuality,
    ) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let plan = VideoPlan {
            codec: VideoCodec::Hevc,
            // В MKV время округлено до миллисекунд, и номера кадров по нему не найти.
            container: Container::Mov,
            size,
            frame_rate: FRAME_RATE,
            depth: EncoderDepth::Ten,
            bits: quality.bits(),
            key_frames: KeyFrames::Each,
        };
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
