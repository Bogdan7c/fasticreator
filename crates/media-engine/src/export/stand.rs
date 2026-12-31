//! Экспорт целиком, но без видеоблока: кадры рисуются по-настоящему, а в файл вместо них ложится чужая картинка, сжатая
//! заранее. Есть только в проверках: настоящий кодер им недоступен, см. модуль [`export`](super).
#![allow(clippy::unwrap_used)]
use super::{
    ExportErrand, ExportSettings, ExportWatch, LayerIssue, OnlyProgress, PictureTrack, Source,
    encode_error, export_by, muxer::Muxer,
};
use crate::{
    error::{EngineError, Result},
    render::{FrameRenderer, RenderedFrame},
    test_support::media,
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use ffmpeg_next::{Packet, Rational, codec, encoder, format, media::Type};
use std::{collections::VecDeque, sync::atomic::AtomicBool, time::Duration};

/// Длиннее этого проверочный файл быть не может: столько кадров сжато заранее.
pub const MOST_FRAMES: usize = 60;
/// Дольше исправная видеокарта кадр проверки не рисует, даже если её изображает процессор.
const PATIENCE: Duration = Duration::from_secs(60);

/// То же, что [`export_for`](super::export_for), кроме самой картинки в файле.
pub fn export_with_ready_picture(
    errand: ExportErrand,
    gpu: &gpu::Gpu,
    timeline: &Timeline,
    settings: &ExportSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    let watch = &mut OnlyProgress(progress);
    export_watched_with_ready_picture(errand, gpu, timeline, settings, cancel, watch)
}

/// То же, но с тем, кто слушает и о самом файле.
pub fn export_watched_with_ready_picture(
    errand: ExportErrand,
    gpu: &gpu::Gpu,
    timeline: &Timeline,
    settings: &ExportSettings,
    cancel: &AtomicBool,
    watch: &mut dyn ExportWatch,
) -> Result<()> {
    let source = Source {
        gpu,
        timeline,
        settings,
    };
    let frame_rate = settings.frame_rate;
    let time_base = Rational::new(frame_rate.denominator as i32, frame_rate.numerator as i32);
    export_by(errand, &source, cancel, watch, |muxer| {
        ReadyPicture::open(muxer, time_base, |_: &RenderedFrame| ())
    })
}

/// То же, а каждый кадр, который ушёл бы кодеру, показывают `look`.
pub fn export_seen_by(
    gpu: &gpu::Gpu,
    timeline: &Timeline,
    settings: &ExportSettings,
    look: impl FnMut(&RenderedFrame),
) -> Result<()> {
    let source = Source {
        gpu,
        timeline,
        settings,
    };
    let frame_rate = settings.frame_rate;
    let time_base = Rational::new(frame_rate.denominator as i32, frame_rate.numerator as i32);
    let mut progress = |_| ();
    export_by(
        ExportErrand::default(),
        &source,
        &AtomicBool::new(false),
        &mut OnlyProgress(&mut progress),
        |muxer| ReadyPicture::open(muxer, time_base, look),
    )
}

struct ReadyPicture<Look> {
    look: Look,
    packets: VecDeque<Packet>,
    stream: usize,
    time_base: Rational,
}

impl<Look> ReadyPicture<Look> {
    fn open(muxer: &mut Muxer, time_base: Rational, look: Look) -> Result<Self> {
        let file = media(
            "ready-picture.hevc",
            &format!(
                "-f lavfi -i testsrc2=s=320x240:r=30 -frames:v {MOST_FRAMES} -pix_fmt yuv420p \
                 -c:v libx265 -x265-params log-level=none:bframes=0"
            ),
        );
        let mut file = format::input(&file).unwrap();
        let codec = encoder::find(codec::Id::HEVC).unwrap();
        let mut track = muxer.add_stream(codec).map_err(encode_error)?;
        track.set_parameters(file.streams().best(Type::Video).unwrap().parameters());
        // SAFETY: дорожка жива, поле — простое число.
        unsafe { (*(*track.as_mut_ptr()).codecpar).codec_tag = 0 }
        let stream = track.index();
        Ok(Self {
            look,
            packets: file.packets().map(|(_, packet)| packet).collect(),
            stream,
            time_base,
        })
    }
}

impl<Look: FnMut(&RenderedFrame)> PictureTrack for ReadyPicture<Look> {
    type Drawn = ();

    fn render(
        &mut self,
        renderer: &mut FrameRenderer,
        timeline: &Timeline,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<((), Vec<LayerIssue>)> {
        let frame = renderer.render(timeline, at, size)?;
        if let Some(submission) = frame.submission {
            renderer.gpu().wait(submission, PATIENCE)?;
        }
        (self.look)(&frame);
        Ok(((), frame.issues))
    }

    fn encode(&mut self, muxer: &mut Muxer, (): (), index: i64) -> Result<()> {
        let mut packet = self
            .packets
            .pop_front()
            .ok_or_else(|| EngineError::Encode("готовых кадров больше нет".into()))?;
        packet.set_pts(Some(index));
        packet.set_dts(Some(index));
        packet.set_duration(1);
        muxer.write_picture(packet, self.stream, self.time_base)
    }

    fn finish(&mut self, _muxer: &mut Muxer) -> Result<()> {
        Ok(())
    }
}
