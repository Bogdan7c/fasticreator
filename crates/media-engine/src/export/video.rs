//! Видеодорожка файла: кадр рисуется шейдером прямо в видеопамяти кодера.
use super::{
    Container, ExportSettings, PictureTrack, VideoCodec,
    coder::{FrameKind, PictureCoder, mark, nothing_to_repeat},
    encode_error,
    muxer::{Muxer, drain},
};
use crate::{
    error::{EngineError, Result},
    ff::{
        hardware::{ENCODER_POOL_SIZE, EncoderPicture, EncoderSurfaces},
        video_block::VideoBlock,
    },
    render::{FrameRenderer, LayerIssue},
    surface::SharedSurface,
    time::{FrameRate, MediaTime},
    timeline::{PixelSize, Timeline},
};
use ffmpeg_next::{
    Dictionary, Error, Packet, Rational, codec, color, encoder, ffi::EAGAIN, format, frame,
};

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
    pub(crate) looks_ahead: LooksAhead,
}

/// Вправе ли кадры опираться на те, что стоят после них.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LooksAhead {
    /// Как умеет кодер.
    IfItCan,
    /// Пакеты выходят в том же порядке, что и кадры, и файл можно кончить на любом из них.
    Never,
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
            looks_ahead: LooksAhead::IfItCan,
        }
    }
}

pub(crate) struct VideoTrack {
    encoder: encoder::Video,
    surfaces: EncoderSurfaces,
    plan: VideoPlan,
    stream: usize,
    time_base: Rational,
    /// Последний кадр: его могут повторить. Держат его только ради катушки и не дольше, чем до следующего.
    last: Option<frame::Video>,
    /// Кодеру сказали, что кадров больше не будет.
    is_ending: bool,
    /// После этого он отдал всё, что начал.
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
    /// Открывает кодер. Файла под ним ещё нет: его заводит [`join`](PictureCoder::join).
    pub(crate) fn start(plan: &VideoPlan) -> Result<Self> {
        // Единственная дверь ко всем кодерам видеоблока. Широкие форматы считают шейдеры, и ему они не мешают.
        if plan.picture != EncoderPicture::Wide {
            VideoBlock::of_process().admits_encoder()?;
        }
        let codec = encoder_of(plan.codec)?;
        let name = codec.name();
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
        if plan.looks_ahead == LooksAhead::Never {
            context.set_max_b_frames(0);
        }
        context.set_colorspace(color::Space::BT709);
        context.set_color_range(color::Range::MPEG);
        // SAFETY: контекст ещё не открыт; ссылкой на поверхности дальше владеет кодер.
        unsafe {
            let raw = context.as_mut_ptr();
            (*raw).color_primaries = color::Primaries::BT709.into();
            (*raw).color_trc = color::TransferCharacteristic::BT709.into();
            (*raw).hw_frames_ctx = surfaces.new_reference()?;
        }
        if plan.container.needs_global_header() {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        Ok(Self {
            encoder,
            surfaces,
            plan: *plan,
            stream: 0,
            time_base,
            last: None,
            is_ending: false,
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
        self.send(&mut surface, index, FrameKind::Any)?;
        self.drain(muxer)
    }

    fn send(&mut self, surface: &mut frame::Video, index: i64, kind: FrameKind) -> Result<()> {
        mark(surface, index, kind);
        surface.set_color_space(color::Space::BT709);
        surface.set_color_range(color::Range::MPEG);
        surface.set_color_primaries(color::Primaries::BT709);
        surface.set_color_transfer_characteristic(color::TransferCharacteristic::BT709);
        self.encoder.send_frame(surface).map_err(encode_error)
    }

    /// Отдаёт готовое файлу.
    fn drain(&mut self, muxer: &mut Muxer) -> Result<()> {
        let (stream, time_base) = self.track();
        self.take(&mut |packet| muxer.write_picture(packet, stream, time_base))
    }
}

impl PictureCoder for VideoTrack {
    fn join(&mut self, muxer: &mut Muxer) -> Result<()> {
        let codec = encoder_of(self.plan.codec)?;
        let mut stream = muxer.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&self.encoder);
        if self.plan.codec == PictureCodec::Delivery(VideoCodec::Hevc)
            && self.plan.container != Container::Mkv
        {
            // С обычной для FFmpeg меткой `hev1` файл не открывают проигрыватели Apple.
            // SAFETY: описание дорожки живо, пока открыт файл; поле — простое число.
            unsafe { (*(*stream.as_mut_ptr()).codecpar).codec_tag = u32::from_le_bytes(*b"hvc1") }
        }
        stream.set_time_base(self.time_base);
        stream.set_avg_frame_rate(self.time_base.invert());
        self.stream = stream.index();
        Ok(())
    }

    fn add(
        &mut self,
        renderer: &mut FrameRenderer,
        picture: &gpu::Texture,
        index: i64,
        kind: FrameKind,
    ) -> Result<()> {
        // Поверхностей у кодера наперечёт: прежнюю отпускают раньше, чем берут новую.
        self.last = None;
        let mut surface = self.draw(renderer, picture)?;
        self.send(&mut surface, index, kind)?;
        self.last = Some(surface);
        Ok(())
    }

    fn repeat(&mut self, index: i64) -> Result<()> {
        let mut surface = self.last.take().ok_or_else(nothing_to_repeat)?;
        self.send(&mut surface, index, FrameKind::Any)?;
        self.last = Some(surface);
        Ok(())
    }

    fn end(&mut self) -> Result<()> {
        self.last = None;
        self.encoder.send_eof().map_err(encode_error)?;
        self.is_ending = true;
        Ok(())
    }

    fn take(&mut self, write: &mut dyn FnMut(Packet) -> Result<()>) -> Result<()> {
        drain(&mut self.encoder, write)?;
        // О конце сказали раньше, и забрали всё до последнего пакета. Сорвалось посередине — кодер ещё пишет, и дождаться его придётся при закрытии.
        self.drained = self.is_ending;
        Ok(())
    }

    fn track(&self) -> (usize, Rational) {
        (self.stream, self.time_base)
    }
}

fn encoder_of(codec: PictureCodec) -> Result<ffmpeg_next::Codec> {
    let name = codec.encoder_name();
    encoder::find_by_name(name).ok_or_else(|| EngineError::Encode(format!("нет кодера {name}")))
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
        self.end()?;
        self.drain(muxer)
    }
}

impl Drop for VideoTrack {
    /// После отмены или ошибки видеокарта ещё дописывает начатые кадры. Освободить их память
    /// раньше нельзя: видеоблок AMD зависает и сбрасывается. Поэтому дожидаемся всех.
    fn drop(&mut self) {
        if self.drained {
            return;
        }
        let Self {
            encoder, is_ending, ..
        } = self;
        let encoder = std::cell::RefCell::new(encoder);
        let troubles = wait_out(
            *is_ending,
            &mut || encoder.borrow_mut().send_eof(),
            // Готовые пакеты уже никому не нужны.
            &mut || encoder.borrow_mut().receive_packet(&mut Packet::empty()),
        );
        for trouble in troubles {
            eprintln!("Кодер закрывают, а он жалуется: {trouble}");
        }
    }
}

/// Дожидается, пока кодер отдаст всё начатое: закрывать его можно только после его `Eof`. Ошибка посреди дела концом не считается, она бывает и об одном кадре, а остальные карта ещё пишет. Ответ —
/// о чём он жаловался.
///
/// `is_told` — о конце ему уже сказали. Может он конца и не принять: сорвалась запись пакета, и последний кадр ещё ждёт внутри. Заберут готовое — примет.
fn wait_out(
    mut is_told: bool,
    say_end: &mut dyn FnMut() -> std::result::Result<(), Error>,
    take: &mut dyn FnMut() -> std::result::Result<(), Error>,
) -> Vec<Error> {
    /// Больше жалоб, чем кадров внутри, у него не бывает: дальше он отказывает раз за разом, и ждать от него нечего. Кто просил о записи, сам решает, сколько терпеть молчащего.
    const MOST_TROUBLES: usize = ENCODER_POOL_SIZE as usize;
    let mut troubles = Vec::new();
    while troubles.len() < MOST_TROUBLES {
        if !is_told {
            match say_end() {
                Ok(()) | Err(Error::Eof) => is_told = true,
                Err(Error::Other { errno }) if errno == EAGAIN => {}
                Err(error) => troubles.push(error),
            }
        }
        match take() {
            Ok(()) => {}
            Err(Error::Eof) => break,
            // Отдавать ему нечего, а о конце он ещё не слышал: скажут снова.
            Err(error) => troubles.push(error),
        }
    }
    troubles
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Кодер без видеокарты: что он ответит на следующие просьбы.
    fn waited(
        is_told: bool,
        ends: &[std::result::Result<(), Error>],
        packets: &[std::result::Result<(), Error>],
    ) -> (Vec<Error>, usize) {
        let (mut ends, mut taken) = (ends.iter(), packets.iter());
        let mut count = 0;
        let troubles = wait_out(
            is_told,
            &mut || *ends.next().unwrap_or(&Err(Error::Eof)),
            &mut || {
                count += 1;
                *taken.next().unwrap_or(&Err(Error::Unknown))
            },
        );
        (troubles, count)
    }

    /// Сорвался один кадр, а за ним ещё два: закрыть кодер раньше, чем он их допишет, нельзя. О беде при этом сказано.
    #[test]
    fn a_coder_is_closed_only_after_its_last_frame() {
        let (ok, end) = (Ok(()), Err(Error::Eof));
        let failed = Error::External;
        assert_eq!(waited(false, &[ok], &[ok, ok, end]), (vec![], 3));
        let (troubles, taken) = waited(false, &[ok], &[ok, Err(failed), ok, ok, end]);
        assert_eq!((troubles, taken), (vec![failed], 5));
        // О конце сказали раньше, и второй раз не говорят.
        assert_eq!(waited(true, &[Err(failed)], &[ok, end]), (vec![], 2));
        // Конца он не принял: полон. Забрали готовое — принял.
        let full = Err(Error::Other { errno: EAGAIN });
        assert_eq!(waited(false, &[full, ok], &[ok, end]), (vec![], 2));
        // Отказывает во всём — ждать больше нечего, и вечно не ждут.
        let (troubles, taken) = waited(false, &[ok], &[]);
        assert_eq!(troubles.len(), ENCODER_POOL_SIZE as usize);
        assert_eq!(taken, troubles.len());
    }
}
