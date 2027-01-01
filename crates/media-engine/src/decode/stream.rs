//! Поток кадров одного файла: точный прыжок к нужному месту и чтение подряд.
//!
//! Кадр остаётся в видеопамяти, если видеокарта умеет этот кодек.
use crate::{
    error::{EngineError, Result, StreamKind},
    ff::{
        hardware::{self, GpuDevice},
        shader_codecs,
        stream_header::hidden_edge,
        video_block::VideoBlock,
    },
    time::MediaTime,
};
use ffmpeg_next::{Error, Packet, Rational, codec, ffi, format, frame};
use std::path::{Path, PathBuf};

/// Отступы назад, если контейнер после seek вернул кадр позже нужного.
const SEEK_BACKOFF_SECONDS: [i64; 4] = [0, 2, 10, 60];

/// Где декодировано видео: интерфейс честно показывает программный путь.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodePath {
    /// Кадры не покидают видеопамять.
    Gpu,
    /// Видеокарта не знает этот кодек: декодирует процессор, кадр один раз загружается в GPU.
    Software,
}

/// Кто записал файл. От этого зависит, чем его выгоднее читать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Footage {
    /// Съёмка и всё остальное, что принёс владелец.
    Imported,
    /// Кадры, которые мы посчитали впрок: они небольшие, и любой их кодек читает видеокарта.
    Prepared,
}

/// Как показывать кадры потока: телефоны пишут повёрнутое видео с пометкой в заголовке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Presentation {
    /// Четверти оборота по часовой стрелке.
    pub(crate) quarter_turns: u8,
    /// Отношение ширины пикселя к высоте.
    pub(crate) pixel_aspect: f64,
}

/// Кадр и его место в файле.
pub(super) struct TimedFrame {
    /// Свой у каждого кадра: по номеру видно, что картинка не изменилась.
    pub(super) serial: u64,
    /// Время от начала файла, а не сырой PTS потока.
    pub(super) at: MediaTime,
    pub(super) frame: frame::Video,
}

impl TimedFrame {
    pub(super) fn decode_path(&self) -> DecodePath {
        if is_on_gpu(&self.frame) {
            DecodePath::Gpu
        } else {
            DecodePath::Software
        }
    }
}

/// Лежит ли кадр в видеопамяти.
fn is_on_gpu(frame: &frame::Video) -> bool {
    matches!(frame.format(), format::Pixel::VAAPI | format::Pixel::VULKAN)
}

pub(super) struct FrameStream {
    path: PathBuf,
    input: format::context::Input,
    decoder: codec::decoder::Video,
    stream_index: usize,
    time_base: Rational,
    /// Начало файла в единицах потока, см. [`super::stream_origin`].
    origin_pts: i64,
    packets_finished: bool,
    next_serial: u64,
    presentation: Presentation,
    /// Край кадра справа и снизу, который файл просит не показывать.
    hidden_edge: (u32, u32),
    /// Декодер открыт для видеокарты, но она ещё может отказаться от файла.
    expects_gpu: bool,
    /// Чей видеоблок читает этот файл. `None` — его читают шейдеры или процессор.
    video_block: Option<&'static VideoBlock>,
    /// Куда вставали в последний раз, в единицах потока.
    sought: i64,
}

// SAFETY: контексты FFmpeg не привязаны к потоку создания, а доступ идёт только через `&mut`.
unsafe impl Send for FrameStream {}

impl FrameStream {
    /// `kept_frames` считает, сколько кадров разом собирается держать владелец: декодер
    /// выдаёт поверхности из пула ограниченного размера и без запаса остановился бы.
    pub(super) fn open(
        path: &Path,
        footage: Footage,
        kept_frames: impl FnOnce(u64) -> usize,
    ) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let input = format::input(path).map_err(|error| EngineError::open(path, error))?;
        let stream = super::video_stream(&input).ok_or_else(|| EngineError::NoStream {
            path: path.to_owned(),
            kind: StreamKind::Video,
        })?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let origin_pts = super::stream_origin(&input, time_base);
        let presentation = read_presentation(&stream);
        let hidden_edge = hidden_edge(&stream);
        let kept_frames = kept_frames(frame_bytes(&stream));
        let OpenDecoder {
            decoder,
            expects_gpu,
            video_block,
        } = open_decoder(path, footage, stream.parameters(), time_base, kept_frames)?;
        Ok(Self {
            path: path.to_owned(),
            input,
            decoder,
            stream_index,
            time_base,
            origin_pts,
            packets_finished: false,
            next_serial: 0,
            presentation,
            hidden_edge,
            expects_gpu,
            video_block,
            sought: origin_pts,
        })
    }

    pub(super) fn presentation(&self) -> Presentation {
        self.presentation
    }

    /// Сколько кадров прочитано за всё время: по этому числу видно, во что обошёлся показ.
    pub(super) fn decoded_frames(&self) -> u64 {
        self.next_serial
    }

    /// Встаёт на ключевой кадр не позже `at` и отдаёт его. При промахе контейнера
    /// отступает дальше.
    pub(super) fn seek_before(&mut self, at: MediaTime) -> Result<Option<TimedFrame>> {
        for backoff in SEEK_BACKOFF_SECONDS {
            let target = at
                .saturating_sub(MediaTime::from_ticks(
                    crate::time::TICKS_PER_SECOND * backoff,
                ))
                .max(MediaTime::ZERO);
            self.seek_to(target)?;
            let first = self.next_frame()?;
            let landed_early = first.as_ref().is_some_and(|frame| frame.at <= at);
            if landed_early || target == MediaTime::ZERO {
                return Ok(first);
            }
        }
        // Дальше отступать дорого: начинаем с начала файла, это всегда верно.
        self.seek_to(MediaTime::ZERO)?;
        self.next_frame()
    }

    fn seek_to(&mut self, target: MediaTime) -> Result<()> {
        let pts = self
            .origin_pts
            .saturating_add(target.to_stream_units(self.time_base));
        self.seek_to_pts(pts)
    }

    fn seek_to_pts(&mut self, pts: i64) -> Result<()> {
        self.sought = pts;
        // SAFETY: контекст открыт, номер потока получен из него же.
        let status = unsafe {
            ffi::avformat_seek_file(
                self.input.as_mut_ptr(),
                self.stream_index as i32,
                i64::MIN,
                pts,
                pts,
                ffi::AVSEEK_FLAG_BACKWARD,
            )
        };
        if status < 0 {
            return Err(EngineError::decode(&self.path, Error::from(status)));
        }
        self.decoder.flush();
        self.packets_finished = false;
        Ok(())
    }

    /// Следующий декодированный кадр либо `None` в конце файла.
    pub(super) fn next_frame(&mut self) -> Result<Option<TimedFrame>> {
        let mut decoded = frame::Video::empty();
        loop {
            match self.decoder.receive_frame(&mut decoded) {
                // Формат карте по силам, а профиль — нет: например, H.264 на 10 бит.
                Ok(()) if self.expects_gpu && !is_on_gpu(&decoded) => {
                    self.leave_gpu()?;
                }
                Ok(()) => {
                    // Память кадра остаётся прежней, меняется только видимая часть.
                    let (right, bottom) = self.hidden_edge;
                    decoded.set_width(decoded.width().saturating_sub(right));
                    decoded.set_height(decoded.height().saturating_sub(bottom));
                    let pts = decoded.timestamp().unwrap_or(self.origin_pts);
                    let at = MediaTime::from_stream_units(
                        pts.saturating_sub(self.origin_pts),
                        self.time_base,
                    );
                    let serial = self.next_serial;
                    self.next_serial += 1;
                    return Ok(Some(TimedFrame {
                        serial,
                        at,
                        frame: decoded,
                    }));
                }
                Err(Error::Eof) => return Ok(None),
                Err(Error::Other { errno }) if errno == ffi::EAGAIN => {
                    if self.packets_finished {
                        return Ok(None);
                    }
                    self.feed_packet()?;
                }
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
        }
    }

    /// Видеокарта отказалась от файла, и её декодер работает в один поток. Открывает обычный,
    /// на всех ядрах, и возвращается туда, откуда читали.
    fn leave_gpu(&mut self) -> Result<()> {
        let parameters = self
            .input
            .stream(self.stream_index)
            .ok_or_else(|| EngineError::NoStream {
                path: self.path.clone(),
                kind: StreamKind::Video,
            })?
            .parameters();
        let decoder = open_on_processor(&self.path, parameters, self.time_base)?;
        self.leaves_video_block();
        self.decoder = decoder;
        (self.expects_gpu, self.video_block) = (false, stand_for(&self.path));
        self.seek_to_pts(self.sought)
    }

    /// Декодер сейчас закроют. Сторожу говорят об этом, только если он и вправду работал на видеоблоке: открытый, но ничего не прочитавший ему не страшен.
    fn leaves_video_block(&self) {
        let Some(block) = self.video_block else {
            return;
        };
        // SAFETY: декодер открыт, и читается одно поле. Поверхности у него есть ровно столько, сколько живёт его место на видеоблоке: FFmpeg заводит их вместе с ним и вместе с ним убирает.
        let has_surfaces = unsafe { !(*self.decoder.as_ptr()).hw_frames_ctx.is_null() };
        if has_surfaces || !self.expects_gpu {
            block.decoder_closes();
        }
    }

    fn feed_packet(&mut self) -> Result<()> {
        loop {
            let mut packet = Packet::empty();
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() != self.stream_index => continue,
                Ok(()) => {
                    return match self.decoder.send_packet(&packet) {
                        // Один битый пакет не должен обрывать весь клип.
                        Ok(()) | Err(Error::InvalidData) => Ok(()),
                        Err(error) => Err(EngineError::decode(&self.path, error)),
                    };
                }
                Err(Error::Eof) => {
                    self.packets_finished = true;
                    return self
                        .decoder
                        .send_eof()
                        .map_err(|error| EngineError::decode(&self.path, error));
                }
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
        }
    }
}

impl Drop for FrameStream {
    fn drop(&mut self) {
        self.leaves_video_block();
    }
}

struct OpenDecoder {
    decoder: codec::decoder::Video,
    expects_gpu: bool,
    video_block: Option<&'static VideoBlock>,
}

/// Чей видеоблок занимает файл, который читают шейдеры или процессор: в проверках — подставной.
fn stand_for(_path: &Path) -> Option<&'static VideoBlock> {
    #[cfg(any(test, feature = "test-support"))]
    return crate::ff::video_block::stand::of_file(_path);
    #[cfg(not(any(test, feature = "test-support")))]
    None
}

/// Открывает декодер на видеокарте. Чего она не умеет — кодек, 4:2:2, 4:4:4, 12 бит, —
/// декодирует процессор.
fn open_decoder(
    path: &Path,
    footage: Footage,
    parameters: codec::Parameters,
    time_base: Rational,
    kept_frames: usize,
) -> Result<OpenDecoder> {
    let codec_id: ffi::AVCodecID = parameters.id().into();
    // SAFETY: параметры потока действительны; формат FFmpeg определил при открытии файла.
    let format =
        unsafe { std::mem::transmute::<i32, ffi::AVPixelFormat>((*parameters.as_ptr()).format) };
    use ffi::AVHWDeviceType::{AV_HWDEVICE_TYPE_VAAPI, AV_HWDEVICE_TYPE_VULKAN};
    let by_video_block = || {
        hardware::find_gpu_decoder(codec_id, AV_HWDEVICE_TYPE_VAAPI)
            .filter(|_| hardware::is_shareable(format))
    };
    let by_shaders = || {
        hardware::find_gpu_decoder(codec_id, AV_HWDEVICE_TYPE_VULKAN)
            .filter(|_| footage == Footage::Prepared)
    };
    let video_block = by_video_block();
    let Some(gpu_decoder) = video_block.or_else(by_shaders) else {
        return Ok(OpenDecoder {
            decoder: open_on_processor(path, parameters, time_base)?,
            expects_gpu: false,
            video_block: stand_for(path),
        });
    };
    let is_by_video_block = video_block.is_some();
    let mut context = codec::context::Context::from_parameters(parameters)
        .map_err(|error| EngineError::open(path, error))?;
    // SAFETY: контекст ещё не открыт, кодек получен из реестра FFmpeg.
    unsafe {
        if is_by_video_block {
            hardware::attach_decoder(context.as_mut_ptr(), GpuDevice::shared()?, kept_frames)?;
        } else {
            shader_codecs::attach_decoder(context.as_mut_ptr(), kept_frames)?;
        }
    }
    let mut decoder = context.decoder();
    decoder.set_packet_time_base(time_base);
    // SAFETY: указатель из реестра FFmpeg живёт до конца процесса.
    let codec = unsafe { codec::codec::Codec::wrap(gpu_decoder.cast_mut()) };
    let decoder = decoder
        .open_as(codec)
        .and_then(codec::decoder::Opened::video)
        .map_err(|error| EngineError::open(path, error))?;
    Ok(OpenDecoder {
        decoder,
        expects_gpu: true,
        video_block: is_by_video_block
            .then(VideoBlock::of_process)
            .or_else(|| stand_for(path)),
    })
}

fn open_on_processor(
    path: &Path,
    parameters: codec::Parameters,
    time_base: Rational,
) -> Result<codec::decoder::Video> {
    let mut context = codec::context::Context::from_parameters(parameters)
        .map_err(|error| EngineError::open(path, error))?;
    // SAFETY: контекст ещё не открыт. Ноль — число потоков по процессору. Обёртка
    // `set_threading` не годится: вместе с числом она запрещает оба вида потоков.
    unsafe { (*context.as_mut_ptr()).thread_count = 0 };
    let mut decoder = context.decoder();
    decoder.set_packet_time_base(time_base);
    decoder
        .video()
        .map_err(|error| EngineError::open(path, error))
}

pub(crate) fn read_presentation(stream: &format::stream::Stream<'_>) -> Presentation {
    // SAFETY: параметры потока живы вместе с открытым файлом; матрица поворота по
    // контракту FFmpeg содержит девять 32-битных чисел.
    unsafe {
        let parameters = (*stream.as_ptr()).codecpar;
        let aspect = (*parameters).sample_aspect_ratio;
        let matrix = ffi::av_packet_side_data_get(
            (*parameters).coded_side_data,
            (*parameters).nb_coded_side_data,
            ffi::AVPacketSideDataType::AV_PKT_DATA_DISPLAYMATRIX,
        );
        let counter_clockwise = if matrix.is_null() {
            0.0
        } else {
            ffi::av_display_rotation_get((*matrix).data.cast())
        };
        let turns = if counter_clockwise.is_finite() {
            (-counter_clockwise / 90.0).round() as i32
        } else {
            0
        };
        Presentation {
            quarter_turns: turns.rem_euclid(4) as u8,
            pixel_aspect: if aspect.num > 0 && aspect.den > 0 {
                f64::from(aspect.num) / f64::from(aspect.den)
            } else {
                1.0
            },
        }
    }
}

/// Сколько памяти занимает кадр потока.
fn frame_bytes(stream: &format::stream::Stream<'_>) -> u64 {
    // SAFETY: параметры потока живы вместе с открытым файлом; описание формата статическое.
    unsafe {
        let parameters = (*stream.as_ptr()).codecpar;
        let pixels = (*parameters).width.max(0) as u64 * (*parameters).height.max(0) as u64;
        let descriptor = ffi::av_pix_fmt_desc_get(std::mem::transmute::<i32, ffi::AVPixelFormat>(
            (*parameters).format,
        ));
        // Формат неизвестен до первого кадра: считаем самый частый, 4:2:0 на 8 бит.
        let bits = if descriptor.is_null() {
            12
        } else {
            ffi::av_get_padded_bits_per_pixel(descriptor).max(0) as u64
        };
        pixels * bits / 8
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
