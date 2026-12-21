//! Видеодорожка файла. Шейдер рисует кадр в общую видеопамять, FFmpeg перекладывает его
//! в поверхность кодера Vulkan. Процессор пикселей не видит.
use super::{ExportSettings, Muxer, VideoCodec, drain, encode_error};
use crate::{
    error::{EngineError, Result},
    ff::{
        graph::{FilterGraph, Node, Pulled},
        hardware::{EncoderSurfaces, GpuDevice},
    },
    gpu::dma_buf::{SharedSurface, SurfaceAccess},
    render::{FrameRenderer, LayerIssue},
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use ffmpeg_next::{Dictionary, Packet, Rational, codec, color, encoder, format, frame};

/// Ключевой кадр не реже раза в две секунды: по файлу удобно перематывать.
const KEYFRAME_SECONDS: u32 = 2;

/// Перекладывает нарисованную поверхность в память кодера Vulkan. Раскладка пикселей
/// у них разная, поэтому нужен один проход внутри видеокарты.
struct ToVulkan {
    graph: FilterGraph,
    input: Node,
    output: Node,
}

impl ToVulkan {
    fn new(sample: &frame::Video, time_base: Rational) -> Result<Self> {
        let mut graph = FilterGraph::new()?;
        let input = graph.add_video_input(sample, time_base, time_base.invert())?;
        let map = graph.add(
            "hwmap",
            &[("derive_device", "vulkan".into()), ("mode", "read".into())],
        )?;
        let copy = graph.add("scale_vulkan", &[("format", "nv12".into())])?;
        let output = graph.add("buffersink", &[])?;
        graph.link(input, map, 0)?;
        graph.link(map, copy, 0)?;
        graph.link(copy, output, 0)?;
        graph.configure()?;
        Ok(Self {
            graph,
            input,
            output,
        })
    }

    fn convert(&mut self, surface: &frame::Video) -> Result<frame::Video> {
        self.graph.push(self.input, surface)?;
        match self.graph.pull_video(self.output)? {
            Pulled::Frame(frame) => Ok(frame),
            Pulled::NeedsInput | Pulled::Finished => Err(EngineError::filter(
                "scale_vulkan",
                "кадр не вышел из графа",
            )),
        }
    }
}

pub(super) struct VideoTrack {
    // Порядок полей важен: кодер закрывается раньше, чем исчезнет память его кадров.
    encoder: encoder::Video,
    to_vulkan: ToVulkan,
    surfaces: EncoderSurfaces,
    stream: usize,
    time_base: Rational,
    /// Кодер получил признак конца и отдал всё, что начал.
    drained: bool,
}

impl VideoCodec {
    const fn encoder_name(self) -> &'static str {
        match self {
            Self::H264 => "h264_vulkan",
            Self::Hevc => "hevc_vulkan",
        }
    }
}

impl VideoTrack {
    pub(super) fn open(
        muxer: &mut Muxer,
        settings: &ExportSettings,
        global_header: bool,
    ) -> Result<Self> {
        let name = settings.codec.encoder_name();
        let codec = encoder::find_by_name(name)
            .ok_or_else(|| EngineError::Encode(format!("нет кодера {name}")))?;
        let rate = settings.frame_rate;
        let time_base = Rational::new(rate.denominator as i32, rate.numerator as i32);
        let surfaces = EncoderSurfaces::new(GpuDevice::shared()?, settings.size)?;
        let to_vulkan = ToVulkan::new(&surfaces.acquire()?, time_base)?;
        let mut context = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()
            .map_err(encode_error)?;
        context.set_width(settings.size.width);
        context.set_height(settings.size.height);
        context.set_format(format::Pixel::VULKAN);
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
            (*raw).hw_frames_ctx = to_vulkan.graph.output_hw_frames(to_vulkan.output)?;
        }
        if global_header {
            context.set_flags(codec::flag::Flags::GLOBAL_HEADER);
        }
        let mut options = Dictionary::new();
        options.set("rc_mode", "vbr");
        let encoder = context
            .open_as_with(codec, options)
            .map_err(|error| EngineError::Encode(format!("{name}: {error}")))?;
        let mut stream = muxer.output.add_stream(codec).map_err(encode_error)?;
        stream.set_parameters(&encoder);
        stream.set_time_base(time_base);
        stream.set_avg_frame_rate(time_base.invert());
        let stream = stream.index();
        Ok(Self {
            encoder,
            to_vulkan,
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
        let picture = self.to_vulkan.convert(&surface)?;
        self.encoder.send_frame(&picture).map_err(encode_error)?;
        drain(muxer, &mut self.encoder, self.stream, self.time_base)
    }

    pub(super) fn finish(&mut self, muxer: &mut Muxer) -> Result<()> {
        self.encoder.send_eof().map_err(encode_error)?;
        drain(muxer, &mut self.encoder, self.stream, self.time_base)?;
        self.drained = true;
        Ok(())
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
