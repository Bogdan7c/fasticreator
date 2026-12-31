//! Видеодорожка файла: кадр рисуется шейдером прямо в видеопамяти кодера.
use super::{
    Container, ExportSettings, PictureTrack, Step, VideoCodec, encode_error,
    muxer::{Muxer, drain},
};
use crate::{
    error::{EngineError, Result},
    ff::hardware::{EncoderPicture, EncoderSurfaces},
    render::{FrameRenderer, LayerIssue},
    surface::SharedSurface,
    time::{FrameRate, MediaTime},
    timeline::{PixelSize, Timeline},
};
use ffmpeg_next::{Dictionary, Packet, Rational, codec, color, encoder, format, frame};

/// Ключевой кадр не реже раза в две секунды: по файлу удобно перематывать.
const KEYFRAME_SECONDS: u32 = 2;

/// Как кодер распоряжается битами.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bits {
    /// Средний поток в битах в секунду: размер файла известен заранее.
    Stream(u64),
    /// Одинаковое качество каждого кадра, сколько бы места он ни занял. Меньше число — точнее.
    Quality(u8),
    /// Точность задаёт сам кодек: у ProRes это его разновидность.
    ByCodec,
}

/// Чем сжаты кадры дорожки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PictureCodec {
    /// Кодек видеоблока.
    Delivery(VideoCodec),
    /// ProRes и APV считают шейдеры, и каждый кадр у них сам по себе.
    ProRes(ProResKind),
    Apv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProResKind {
    Light,
    Standard,
    HighQuality,
}

/// Как часто стоят кадры, которые читаются без соседних.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyFrames {
    /// Файл меньше, но прыжок по нему декодирует и всё, что стоит до нужного кадра.
    EverySeconds(u32),
    EveryFrames(u32),
    /// Любой кадр читается сразу, и вперёд, и назад.
    Each,
}

/// Дорожка, которую предстоит записать.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VideoPlan {
    pub(crate) codec: PictureCodec,
    pub(crate) container: Container,
    pub(crate) size: PixelSize,
    pub(crate) frame_rate: FrameRate,
    pub(crate) picture: EncoderPicture,
    pub(crate) bits: Bits,
    pub(crate) key_frames: KeyFrames,
}

impl From<&ExportSettings> for VideoPlan {
    fn from(settings: &ExportSettings) -> Self {
        Self {
            codec: PictureCodec::Delivery(settings.codec),
            container: settings.container,
            size: settings.size,
            frame_rate: settings.frame_rate,
            picture: EncoderPicture::Eight,
            bits: Bits::Stream(settings.video_bit_rate),
            key_frames: KeyFrames::EverySeconds(KEYFRAME_SECONDS),
        }
    }
}

pub(crate) struct VideoTrack {
    encoder: encoder::Video,
    surfaces: EncoderSurfaces,
    stream: usize,
    time_base: Rational,
    /// Кодер получил признак конца и отдал всё, что начал.
    drained: bool,
}

impl PictureCodec {
    const fn encoder_name(self) -> &'static str {
        match self {
            Self::Delivery(VideoCodec::H264) => "h264_vaapi",
            Self::Delivery(VideoCodec::Hevc) => "hevc_vaapi",
            Self::Delivery(VideoCodec::Av1) => "av1_vaapi",
            Self::ProRes(_) => "prores_ks_vulkan",
            Self::Apv => "apv_vulkan",
        }
    }
}

impl ProResKind {
    /// Имя разновидности у кодера.
    const fn profile(self) -> &'static str {
        match self {
            Self::Light => "lt",
            Self::Standard => "standard",
            Self::HighQuality => "hq",
        }
    }
}

impl VideoTrack {
    pub(crate) fn open(muxer: &mut Muxer, plan: &VideoPlan) -> Result<Self> {
        let name = plan.codec.encoder_name();
        let codec = encoder::find_by_name(name)
            .ok_or_else(|| EngineError::Encode(format!("нет кодера {name}")))?;
        let rate = plan.frame_rate;
        let time_base = Rational::new(rate.denominator as i32, rate.numerator as i32);
        let surfaces = EncoderSurfaces::new(plan.size, plan.picture)?;
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()
            .map_err(encode_error)?;
        context.set_width(plan.size.width);
        context.set_height(plan.size.height);
        context.set_format(match plan.picture {
            EncoderPicture::Eight | EncoderPicture::Ten => format::Pixel::VAAPI,
            EncoderPicture::Wide => format::Pixel::VULKAN,
        });
        context.set_time_base(time_base);
        context.set_frame_rate(Some(time_base.invert()));
        context.set_aspect_ratio(Rational::new(1, 1));
        let mut options = Dictionary::new();
        match plan.bits {
            Bits::Stream(bit_rate) => {
                context.set_bit_rate(bit_rate as usize);
                // Сложным сценам разрешаем полуторный поток.
                context.set_max_bit_rate((bit_rate * 3 / 2) as usize);
                options.set("rc_mode", "VBR");
            }
            Bits::Quality(step) => match plan.codec {
                PictureCodec::Apv => options.set("qp", &step.to_string()),
                PictureCodec::Delivery(VideoCodec::Av1) => {
                    options.set("rc_mode", "CQP");
                    // Своей ручки точности у кодера AV1 нет, он смотрит на общую.
                    options.set("global_quality", &step.to_string());
                }
                _ => {
                    options.set("rc_mode", "CQP");
                    options.set("qp", &step.to_string());
                }
            },
            Bits::ByCodec => {}
        }
        if let PictureCodec::ProRes(kind) = plan.codec {
            options.set("profile", kind.profile());
        }
        context.set_gop(match plan.key_frames {
            KeyFrames::EverySeconds(seconds) => {
                (rate.numerator / rate.denominator).max(1) * seconds
            }
            KeyFrames::EveryFrames(frames) => frames,
            KeyFrames::Each => 1,
        });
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
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        let mut stream = muxer.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        if plan.codec == PictureCodec::Delivery(VideoCodec::Hevc)
            && plan.container != Container::Mkv
        {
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

    /// Кладёт готовую картинку в новую поверхность кодера.
    pub(crate) fn draw(
        &mut self,
        renderer: &mut FrameRenderer,
        picture: &gpu::Texture,
    ) -> Result<frame::Video> {
        let (surface, shared) = self.surface(renderer)?;
        renderer.picture_for_encoder(picture, &shared)?;
        Ok(surface)
    }

    fn surface(&self, renderer: &FrameRenderer) -> Result<(frame::Video, SharedSurface)> {
        let surface = self.surfaces.acquire()?;
        let shared = SharedSurface::import(renderer.gpu(), &surface, gpu::SharedUse::Render)?;
        Ok((surface, shared))
    }

    pub(crate) fn encode(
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
        self.drain(muxer, &mut || Ok(()))
    }

    /// Дописывает дорожку и после каждого кадра зовёт `step`.
    pub(crate) fn finish_in_steps(&mut self, muxer: &mut Muxer, step: Step<'_>) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)?;
        self.drain(muxer, step)?;
        self.drained = true;
        Ok(())
    }

    fn drain(&mut self, muxer: &mut Muxer, step: Step<'_>) -> Result<()> {
        drain(&mut self.encoder, |packet| {
            muxer.write_picture(packet, self.stream, self.time_base)?;
            step()
        })
    }
}

impl PictureTrack for VideoTrack {
    type Drawn = frame::Video;

    /// Рисует момент монтажа в новую поверхность кодера.
    fn render(
        &mut self,
        renderer: &mut FrameRenderer,
        timeline: &Timeline,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<(frame::Video, Vec<LayerIssue>)> {
        let (surface, shared) = self.surface(renderer)?;
        let issues = renderer.render_for_encoder(timeline, at, size, &shared)?;
        Ok((surface, issues))
    }

    fn encode(&mut self, muxer: &mut Muxer, drawn: frame::Video, index: i64) -> Result<()> {
        Self::encode(self, muxer, drawn, index)
    }

    fn finish(&mut self, muxer: &mut Muxer) -> Result<()> {
        self.finish_in_steps(muxer, &mut || Ok(()))
    }
}

impl Drop for VideoTrack {
    /// После отмены или ошибки видеокарта ещё дописывает начатые кадры. Освободить их память
    /// раньше нельзя: видеоблок AMD зависает и сбрасывается. Поэтому дожидаемся всех.
    fn drop(&mut self) {
        if self.drained {
            return;
        }
        // Дважды, потому что с первого раза кодер может конца не принять: сорвалась запись пакета, и последний кадр ещё ждёт внутри. Заберут готовое — примет.
        // А если о конце уже сказали, но дописать не дали, он откажет, и начатое всё равно допишет.
        for _ in 0..2 {
            let _ = self.encoder.send_eof();
            // Готовые пакеты уже никому не нужны; цикл кончается на Eof или первой ошибке.
            while self.encoder.receive_packet(&mut Packet::empty()).is_ok() {}
        }
    }
}
