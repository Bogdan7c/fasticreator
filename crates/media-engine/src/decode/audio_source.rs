//! Откуда цепочка обработки берёт звук: подряд из файла, задом наперёд или из готового сведения.
//!
//! Обратный ход разворачивает звук до эффектов и скорости, поэтому они работают одинаково
//! в обе стороны и не щёлкают на стыках кусков.
use super::audio::{AudioReader, AudioShape};
use super::plain_sound::{FileSound, PlainSound, PlainStream, packed_frame};
use crate::{
    error::{EngineError, Result, StreamKind},
    time::MediaTime,
    timeline::{AudioFormat, PlaybackSpeed},
};
use ffmpeg_next::{Error, Packet, Rational, codec, ffi, format, frame, media};
use std::path::{Path, PathBuf};

/// Декодеру с перекрытием блоков (AAC, Opus) нужен разгон до точки старта.
const DECODER_PREROLL: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 5);
/// Каждый кусок обратного хода — отдельный прыжок по файлу: длинный кусок реже дёргает диск,
/// короткий быстрее отзывается на перемотку.
const BACKWARD_CHUNK: MediaTime = MediaTime::from_ticks(crate::time::TICKS_PER_SECOND / 2);

pub(super) enum SoundSource {
    Forward(SoundStream),
    Backward(BackwardSound),
    /// Готовый звук, который берётся не из файла.
    Plain(PlainStream),
}

impl SoundSource {
    /// Ставит источник на момент файла `at`: время следующих кадров считается от него.
    pub(super) fn start_at(&mut self, at: MediaTime) -> Result<()> {
        match self {
            Self::Forward(stream) => stream.start_at(at),
            Self::Backward(sound) => {
                sound.start_at(at);
                Ok(())
            }
            Self::Plain(sound) => {
                sound.start_at(at);
                Ok(())
            }
        }
    }

    /// Следующий кадр звука; его время — отсчёты от точки старта в частоте самого кадра.
    pub(super) fn next(&mut self) -> Result<Option<frame::Audio>> {
        match self {
            Self::Forward(stream) => stream.next(),
            Self::Backward(sound) => sound.next(),
            Self::Plain(sound) => sound.next(),
        }
    }
}

/// Звуковой поток файла.
pub(super) struct SoundStream {
    path: PathBuf,
    input: format::context::Input,
    decoder: codec::decoder::Audio,
    stream_index: usize,
    time_base: Rational,
    /// Начало файла в единицах потока, см. [`super::stream_origin`].
    origin_pts: i64,
    start: MediaTime,
}

// SAFETY: контексты FFmpeg не привязаны к потоку создания, а доступ идёт только через `&mut`.
unsafe impl Send for SoundStream {}

impl SoundStream {
    pub(super) fn open(path: &Path) -> Result<Self> {
        crate::ff::ensure_initialized()?;
        let input = format::input(path).map_err(|error| EngineError::open(path, error))?;
        let stream =
            input
                .streams()
                .best(media::Type::Audio)
                .ok_or_else(|| EngineError::NoStream {
                    path: path.to_owned(),
                    kind: StreamKind::Audio,
                })?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let mut decoder = codec::context::Context::from_parameters(stream.parameters())
            .map_err(|error| EngineError::open(path, error))?
            .decoder();
        decoder.set_packet_time_base(time_base);
        let decoder = decoder
            .audio()
            .map_err(|error| EngineError::open(path, error))?;
        let origin_pts = super::stream_origin(&input, time_base);
        Ok(Self {
            path: path.to_owned(),
            input,
            decoder,
            stream_index,
            time_base,
            origin_pts,
            start: MediaTime::ZERO,
        })
    }

    fn start_at(&mut self, at: MediaTime) -> Result<()> {
        let from = at.saturating_sub(DECODER_PREROLL).max(MediaTime::ZERO);
        let pts = self
            .origin_pts
            .saturating_add(from.to_stream_units(self.time_base));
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
        self.start = at;
        Ok(())
    }

    fn next(&mut self) -> Result<Option<frame::Audio>> {
        let mut decoded = frame::Audio::empty();
        loop {
            match self.decoder.receive_frame(&mut decoded) {
                Ok(()) => {
                    let at = MediaTime::from_stream_units(
                        decoded
                            .timestamp()
                            .unwrap_or(self.origin_pts)
                            .saturating_sub(self.origin_pts),
                        self.time_base,
                    );
                    let sample_rate = decoded.rate();
                    // Разгон декодера получает отрицательное время, цепочка его отрежет.
                    decoded.set_pts(Some(at.saturating_sub(self.start).to_samples(sample_rate)));
                    return Ok(Some(decoded));
                }
                Err(Error::Eof) => return Ok(None),
                Err(Error::Other { errno }) if errno == ffi::EAGAIN => {}
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
            let mut packet = Packet::empty();
            let sent = match packet.read(&mut self.input) {
                Ok(()) if packet.stream() != self.stream_index => continue,
                Ok(()) => self.decoder.send_packet(&packet),
                Err(Error::Eof) => self.decoder.send_eof(),
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            };
            match sent {
                // Один битый пакет не должен обрывать весь клип.
                Ok(()) | Err(Error::InvalidData | Error::Eof) => {}
                Err(error) => return Err(EngineError::decode(&self.path, error)),
            }
        }
    }
}

/// Звук задом наперёд: куски читаются обычным образом и переворачиваются.
pub(super) struct BackwardSound {
    /// Тот же звук без эффектов и на обычной скорости.
    plain: Box<dyn PlainSound>,
    format: AudioFormat,
    /// Отсчёт, перед которым заканчивается ещё не отданная часть.
    left: i64,
    given: i64,
}

impl BackwardSound {
    pub(super) const fn new(plain: Box<dyn PlainSound>, format: AudioFormat) -> Self {
        Self {
            plain,
            format,
            left: 0,
            given: 0,
        }
    }

    pub(super) fn open(path: &Path, format: AudioFormat) -> Result<Self> {
        let reader = AudioReader::open(
            path,
            AudioShape {
                format,
                speed: PlaybackSpeed::NORMAL,
            },
        )?;
        Ok(Self::new(Box::new(FileSound::new(reader)), format))
    }

    fn start_at(&mut self, at: MediaTime) {
        self.left = at.to_samples(self.format.sample_rate);
        self.given = 0;
    }

    fn next(&mut self) -> Result<Option<frame::Audio>> {
        let rate = self.format.sample_rate;
        let count = BACKWARD_CHUNK.to_samples(rate).min(self.left);
        // Дошли до начала звука.
        let Some(length) = usize::try_from(count).ok().filter(|length| *length > 0) else {
            return Ok(None);
        };
        self.left -= count;
        let mut turned = packed_frame(self.format, length, self.given);
        self.given += count;
        let samples: &mut [f32] = turned.plane_mut(0);
        self.plain.read_at(self.left, samples)?;
        // Разворот всего куска меняет местами и каналы — возвращаем их порядок.
        samples.reverse();
        for moment in samples.chunks_exact_mut(usize::from(self.format.channels.max(1))) {
            moment.reverse();
        }
        Ok(Some(turned))
    }
}
