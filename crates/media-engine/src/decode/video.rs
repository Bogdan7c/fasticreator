//! Читатель видео: отдаёт кадр, который виден в заданный момент исходника.
//!
//! Подряд идущие запросы читают файл последовательно, далёкий прыжок выполняет seek.
//! Кадр остаётся в видеопамяти, если видеокарта умеет этот кодек.
use crate::{
    error::{EngineError, Result, StreamKind},
    ff::{
        hardware::{self, GpuDevice},
        video_block,
    },
    time::MediaTime,
};
use ffmpeg_next::{Error, Packet, Rational, codec, ffi, format, frame};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

/// На столько вперёд дешевле дочитать подряд, чем искать ключевой кадр заново.
const SEQUENTIAL_READ_LIMIT: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND * 2);
/// Отступы назад, если контейнер после seek вернул кадр позже нужного.
/// Сколько показанных кадров помнить. Пауза и шаг назад не ищут ключевой кадр заново;
/// больше держать нельзя: поверхностей у декодера ограниченное число.
const HISTORY_FRAMES: usize = 4;
const SEEK_BACKOFF_SECONDS: [i64; 4] = [0, 2, 10, 60];

/// Где декодировано видео: интерфейс честно показывает программный путь.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodePath {
    /// Кадры не покидают видеопамять.
    Gpu,
    /// Видеокарта не знает этот кодек: декодирует процессор, кадр один раз загружается в GPU.
    Software,
}

/// Как показывать кадры потока: телефоны пишут повёрнутое видео с пометкой в заголовке.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Presentation {
    /// Четверти оборота по часовой стрелке.
    pub(crate) quarter_turns: u8,
    /// Отношение ширины пикселя к высоте.
    pub(crate) pixel_aspect: f64,
}

/// Кадр вместе с номером: по номеру видно, что картинка не изменилась.
pub(crate) struct DecodedFrame<'reader> {
    pub(crate) frame: &'reader frame::Video,
    pub(crate) serial: u64,
}

struct TimedFrame {
    serial: u64,
    /// Время от начала файла, а не сырой PTS потока.
    at: MediaTime,
    frame: frame::Video,
}

pub(crate) struct VideoReader {
    path: PathBuf,
    input: format::context::Input,
    decoder: codec::decoder::Video,
    stream_index: usize,
    time_base: Rational,
    /// Начало файла в единицах потока, см. [`super::stream_origin`].
    start_pts: i64,
    /// Кадры прямо перед `current`, от старого к новому.
    history: VecDeque<TimedFrame>,
    /// Кадр, показанный последним.
    current: Option<TimedFrame>,
    /// Следующий кадр: без него нельзя узнать, что текущий ещё виден.
    upcoming: Option<TimedFrame>,
    packets_finished: bool,
    next_serial: u64,
    presentation: Presentation,
}

// SAFETY: контексты FFmpeg не привязаны к потоку создания, а доступ идёт только через `&mut`.
unsafe impl Send for VideoReader {}

impl VideoReader {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let _permit = video_block::decode_permit();
        let input = format::input(path).map_err(|error| EngineError::open(path, error))?;
        let stream = super::video_stream(&input).ok_or_else(|| EngineError::NoStream {
            path: path.to_owned(),
            kind: StreamKind::Video,
        })?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let start_pts = super::stream_origin(&input, time_base);
        let presentation = read_presentation(&stream);
        let decoder = open_decoder(path, stream.parameters(), time_base)?;
        Ok(Self {
            path: path.to_owned(),
            input,
            decoder,
            stream_index,
            time_base,
            start_pts,
            history: VecDeque::new(),
            current: None,
            upcoming: None,
            packets_finished: false,
            next_serial: 0,
            presentation,
        })
    }

    pub(crate) fn presentation(&self) -> Presentation {
        self.presentation
    }

    /// Кадр, видимый в момент `at`. За концом файла удерживается последний кадр,
    /// до начала — первый. `None` означает, что в потоке нет ни одного кадра.
    pub(crate) fn frame_at(&mut self, at: MediaTime) -> Result<Option<DecodedFrame<'_>>> {
        let _permit = video_block::decode_permit();
        if self.needs_seek(at) {
            self.seek_before(at)?;
        }
        self.advance_to(at)?;
        Ok(self.visible_at(at).map(|timed| DecodedFrame {
            frame: &timed.frame,
            serial: timed.serial,
        }))
    }

    /// Уже прочитанный кадр, который виден в момент `at`.
    fn visible_at(&self, at: MediaTime) -> Option<&TimedFrame> {
        self.current
            .iter()
            .chain(self.history.iter().rev())
            .find(|timed| timed.at <= at)
            .or(self.current.as_ref())
            .or(self.upcoming.as_ref())
    }

    /// Каким путём декодирован последний отданный кадр.
    pub(crate) fn decode_path(&self) -> Option<DecodePath> {
        let timed = self.current.as_ref().or(self.upcoming.as_ref())?;
        Some(if timed.frame.format() == format::Pixel::VAAPI {
            DecodePath::Gpu
        } else {
            DecodePath::Software
        })
    }

    fn needs_seek(&self, at: MediaTime) -> bool {
        match (&self.current, &self.upcoming) {
            // Нужный момент раньше всего, что ещё помним.
            (Some(current), _) if at < current.at => {
                self.history.front().is_none_or(|oldest| at < oldest.at)
            }
            (None, Some(upcoming)) if at < upcoming.at => false,
            (_, Some(upcoming)) => at > upcoming.at.saturating_add(SEQUENTIAL_READ_LIMIT),
            // Конец файла: последний кадр уже у нас, искать дальше нечего.
            (Some(_), None) => false,
            // Ничего не читали: далёкий старт сразу ищет ключевой кадр.
            (None, None) => at > SEQUENTIAL_READ_LIMIT,
        }
    }

    /// Встаёт на ключевой кадр не позже `at` и при промахе контейнера отступает дальше.
    fn seek_before(&mut self, at: MediaTime) -> Result<()> {
        for backoff in SEEK_BACKOFF_SECONDS {
            let target = at
                .saturating_sub(MediaTime::from_ticks(
                    crate::time::TICKS_PER_SECOND * backoff,
                ))
                .max(MediaTime::ZERO);
            self.seek_to(target)?;
            self.upcoming = self.decode_next()?;
            let landed_early = self.upcoming.as_ref().is_some_and(|frame| frame.at <= at);
            if landed_early || target == MediaTime::ZERO {
                return Ok(());
            }
        }
        // Дальше отступать дорого: начинаем с начала файла, это всегда верно.
        self.seek_to(MediaTime::ZERO)
    }

    fn seek_to(&mut self, target: MediaTime) -> Result<()> {
        let pts = self
            .start_pts
            .saturating_add(target.to_stream_units(self.time_base));
        // SAFETY: контекст открыт, номер потока получен из него же.
        let status = unsafe {
            ffi::avformat_seek_file(
                self.input.as_mut_ptr(),
                self.stream_index as i32,
                i64::MIN,
                pts,
                pts,
                ffi::AVSEEK_FLAG_BACKWARD as i32,
            )
        };
        if status < 0 {
            return Err(EngineError::decode(&self.path, Error::from(status)));
        }
        self.decoder.flush();
        self.history.clear();
        self.current = None;
        self.upcoming = None;
        self.packets_finished = false;
        Ok(())
    }

    /// Читает подряд, пока следующий кадр не окажется позже нужного момента.
    fn advance_to(&mut self, at: MediaTime) -> Result<()> {
        loop {
            if self.upcoming.is_none() {
                self.upcoming = self.decode_next()?;
            }
            match &self.upcoming {
                Some(upcoming) if upcoming.at <= at => {
                    if self.history.len() == HISTORY_FRAMES {
                        self.history.pop_front();
                    }
                    self.history.extend(self.current.take());
                    self.current = self.upcoming.take();
                }
                _ => return Ok(()),
            }
        }
    }

    /// Следующий декодированный кадр либо `None` в конце файла.
    fn decode_next(&mut self) -> Result<Option<TimedFrame>> {
        let mut decoded = frame::Video::empty();
        loop {
            match self.decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    let pts = decoded.timestamp().unwrap_or(self.start_pts);
                    let at = MediaTime::from_stream_units(
                        pts.saturating_sub(self.start_pts),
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

/// Открывает декодер на видеокарте, а без поддержки кодека — обычный.
fn open_decoder(
    path: &Path,
    parameters: codec::Parameters,
    time_base: Rational,
) -> Result<codec::decoder::Video> {
    let codec_id: ffi::AVCodecID = parameters.id().into();
    let gpu_decoder = hardware::find_gpu_decoder(codec_id);
    let mut context = codec::context::Context::from_parameters(parameters)
        .map_err(|error| EngineError::open(path, error))?;
    if let Some(gpu_decoder) = gpu_decoder {
        let device = GpuDevice::shared()?;
        // SAFETY: контекст ещё не открыт, кодек получен из реестра FFmpeg.
        unsafe { hardware::attach_decoder(context.as_mut_ptr(), device)? };
        let mut decoder = context.decoder();
        decoder.set_packet_time_base(time_base);
        // SAFETY: указатель из реестра FFmpeg живёт до конца процесса.
        let codec = unsafe { codec::codec::Codec::wrap(gpu_decoder.cast_mut()) };
        return decoder
            .open_as(codec)
            .and_then(codec::decoder::Opened::video)
            .map_err(|error| EngineError::open(path, error));
    }
    // 0 — FFmpeg сам выберет число потоков по процессору.
    context.set_threading(codec::threading::Config::count(0));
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
