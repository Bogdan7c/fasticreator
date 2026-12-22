//! Видеодорожка файла: кадр рисуется шейдером прямо в видеопамяти кодера.
use super::{Container, ExportSettings, Muxer, VideoCodec, drain, encode_error};
use crate::{
    error::{EngineError, Result},
    ff::hardware::{EncoderSurfaces, GpuDevice},
    gpu::dma_buf::{SharedSurface, SurfaceAccess},
    render::{FrameRenderer, LayerIssue},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use ffmpeg_next::{Dictionary, Packet, Rational, codec, color, encoder, format, frame};

/// Ключевой кадр не реже раза в две секунды: по файлу удобно перематывать.
const KEYFRAME_SECONDS: u32 = 2;

pub(super) struct VideoTrack {
    encoder: encoder::Video,
    surfaces: EncoderSurfaces,
    stream: usize,
    time_base: Rational,
    /// Кодер получил признак конца и отдал всё, что начал.
    drained: bool,
}

impl VideoCodec {
    const fn encoder_name(self) -> &'static str {
        match self {
            Self::H264 => "h264_vaapi",
            Self::Hevc => "hevc_vaapi",
            Self::Av1 => "av1_vaapi",
        }
    }
}

impl VideoTrack {
    pub(super) fn open(muxer: &mut Muxer, settings: &ExportSettings) -> Result<Self> {
        let name = settings.codec.encoder_name();
        let codec = encoder::find_by_name(name)
            .ok_or_else(|| EngineError::Encode(format!("нет кодера {name}")))?;
        let rate = settings.frame_rate;
        let time_base = Rational::new(rate.denominator as i32, rate.numerator as i32);
        let surfaces = EncoderSurfaces::new(GpuDevice::shared()?, settings.size)?;
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()
            .map_err(encode_error)?;
        context.set_width(settings.size.width);
        context.set_height(settings.size.height);
        context.set_format(format::Pixel::VAAPI);
        context.set_time_base(time_base);
        context.set_frame_rate(Some(time_base.invert()));
        context.set_aspect_ratio(Rational::new(1, 1));
        context.set_bit_rate(settings.video_bit_rate as usize);
        // Сложным сценам разрешаем полуторный поток.
        context.set_max_bit_rate((settings.video_bit_rate * 3 / 2) as usize);
        context.set_gop((rate.numerator / rate.denominator).max(1) * KEYFRAME_SECONDS);
        context.set_colorspace(color::Space::BT709);
        context.set_color_range(color::Range::MPEG);
        // SAFETY: контекст ещё не открыт; ссылкой на поверхности дальше владеет кодер.
        unsafe {
            let raw = context.as_mut_ptr();
            (*raw).color_primaries = color::Primaries::BT709.into();
            (*raw).color_trc = color::TransferCharacteristic::BT709.into();
            (*raw).hw_frames_ctx = surfaces.new_reference()?;
        }
        if muxer.needs_global_header() {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let mut options = Dictionary::new();
        options.set("rc_mode", "VBR");
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        let mut stream = muxer.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        if settings.codec == VideoCodec::Hevc && settings.container != Container::Mkv {
            // С обычной для FFmpeg меткой `hev1` файл не открывают проигрыватели Apple.
            // SAFETY: описание дорожки живо, пока открыт файл; поле — простое число.
            unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = u32::from_le_bytes(*b"hvc1") }
        }
        stream.set_time_base(time_base);
        stream.set_avg_frame_rate(time_base.invert());
        let stream = stream.index();
        Ok(Self {
            encoder,
            surfaces,
            stream,
            time_base,
            drained: false,
        })
    }

    /// Рисует момент монтажа в новую поверхность кодера.
    pub(super) fn render(
        &mut self,
        renderer: &mut FrameRenderer,
        timeline: &Timeline,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<(frame::Video, Vec<LayerIssue>)> {
        let surface = self.surfaces.acquire()?;
        let shared = SharedSurface::import(renderer.gpu(), &surface, SurfaceAccess::Render)?;
        let issues = renderer.render_for_encoder(timeline, at, size, &shared)?;
        shared.release_to_encoder(renderer.gpu())?;
        Ok((surface, issues))
    }

    pub(super) fn encode(
        &mut self,
        muxer: &mut Muxer,
        mut surface: frame::Video,
        index: i64,
    ) -> Result<()> {
        surface.set_pts(Some(index));
        surface.set_color_space(color::Space::BT709);
        surface.set_color_range(color::Range::MPEG);
        surface.set_color_primaries(color::Primaries::BT709);
        surface.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
        self.encoder.send_frame(&surface).map_err(encode_error)?;
        self.drain(muxer)
    }

    pub(super) fn finish(&mut self, muxer: &mut Muxer) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)?;
        self.drain(muxer)?;
        self.drained = true;
        Ok(())
    }

    fn drain(&mut self, muxer: &mut Muxer) -> Result<()> {
        drain(&mut self.encoder, |packet| {
            muxer.write_picture(packet, self.stream, self.time_base)
        })
    }
}

impl Drop for VideoTrack {
    /// После отмены или ошибки видеокарта ещё дописывает начатые кадры. Освободить их память
    /// раньше нельзя: видеоблок AMD зависает и сбрасывается. Поэтому дожидаемся всех.
    fn drop(&mut self) {
        if self.drained || self.encoder.send_eof().is_err() {
            return;
        }
        // Готовые пакеты уже никому не нужны; цикл кончается на Eof или первой ошибке.
        while self.encoder.receive_packet(&mut Packet::empty()).is_ok() {}
    }
}
