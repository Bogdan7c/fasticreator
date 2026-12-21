//! Экспорт: тот же сборщик кадра и тот же микшер, что в превью, пишут файл.
//!
//! Файл сначала создаётся под временным именем рядом с целью и переименовывается только
//! целиком готовым. Отмена или сбой не портят прежний файл и не оставляют обломков.
//!
//! Кодер — VAAPI. Консольный FFmpeg 9.1 на Radeon 780M (Mesa 26.3.1, ядро 7.3.7) пишет через него
//! H.264, HEVC и AV1 без сбоев: одновременно с декодированием, после рисования в Vulkan и после
//! обрыва на ходу. Кадр VAAPI, отданный кодеру Vulkan (`hwmap` + `h264_vulkan`), подвешивает
//! видеоблок и в консоли, поэтому такой связки здесь быть не должно.
//!
//! ВНИМАНИЕ: в свежем процессе экспорт проходит (15 запусков из 15), а в процессе, который до этого
//! уже открывал и закрывал декодеры, подвешивает видеоблок даже без параллельной работы. Причина
//! внутри процесса ещё не найдена. После сброса видеоблока Mesa завершает весь процесс (`abort`),
//! поэтому запускать экспорт внутри редактора нельзя: пропали бы несохранённые правки.
mod audio;
mod video;

#[cfg(test)]
mod tests;

use crate::{
    audio::AudioMixer,
    error::{EngineError, Result},
    ff::video_block,
    gpu::GpuContext,
    render::{FrameRenderer, LayerIssue},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{PixelSize, Timeline, VisualContent},
};
use ffmpeg_next::{Dictionary, Packet, Rational, encoder, ffi, format};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundTrack {
    /// Звук AAC с указанным числом бит в секунду.
    Aac {
        bit_rate: u32,
    },
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub path: PathBuf,
    /// Кусок монтажа, который попадёт в файл.
    pub range: MediaRange,
    pub size: PixelSize,
    pub frame_rate: FrameRate,
    pub container: Container,
    pub codec: VideoCodec,
    /// Средний поток видео в битах в секунду.
    pub video_bit_rate: u64,
    pub sound: SoundTrack,
}

impl Container {
    /// Имя модуля записи в FFmpeg.
    const fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "matroska",
        }
    }
}

/// Временный файл рядом с целью. Если его не довели до конца, удаляется сам.
struct UnfinishedFile {
    temporary: PathBuf,
    target: PathBuf,
}

impl UnfinishedFile {
    fn new(target: &Path) -> Result<Self> {
        let name = target
            .file_name()
            .ok_or_else(|| EngineError::InvalidRequest("в пути экспорта нет имени файла".into()))?;
        let mut hidden = std::ffi::OsString::from(".");
        hidden.push(name);
        hidden.push(format!(".{}.part", std::process::id()));
        Ok(Self {
            temporary: target.with_file_name(hidden),
            target: target.to_owned(),
        })
    }

    fn publish(self) -> Result<()> {
        std::fs::rename(&self.temporary, &self.target).map_err(|error| EngineError::Output {
            path: self.target.clone(),
            reason: error.to_string(),
        })
    }
}

impl Drop for UnfinishedFile {
    fn drop(&mut self) {
        // После успешного переименования файла уже нет; других ошибок здесь не исправить.
        let _ = std::fs::remove_file(&self.temporary);
    }
}

/// Открытый файл и правило пересчёта времени пакетов.
struct Muxer {
    output: format::context::Output,
    path: PathBuf,
}

impl Muxer {
    fn write(&mut self, mut packet: Packet, stream: usize, time_base: Rational) -> Result<()> {
        let stream_base = self
            .output
            .stream(stream)
            .map_or(time_base, |stream| stream.time_base());
        packet.set_stream(stream);
        packet.rescale_ts(time_base, stream_base);
        packet
            .write_interleaved(&mut self.output)
            .map_err(|error| self.failure(error))
    }

    fn failure(&self, reason: impl std::fmt::Display) -> EngineError {
        EngineError::Output {
            path: self.path.clone(),
            reason: reason.to_string(),
        }
    }
}

/// Идёт ли сейчас экспорт. Превью в это время не обновляется, см. `ff::video_block`.
pub fn is_running() -> bool {
    video_block::is_exclusive()
}

/// Записывает кусок монтажа в файл. `progress` получает долю готового от 0 до 1.
/// Любой слой со сбоем останавливает экспорт: тихо потерянный клип хуже ошибки.
pub fn export(
    gpu: &GpuContext,
    timeline: &Timeline,
    settings: &ExportSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    validate(timeline, settings)?;
    crate::ff::ensure_initialized()?;
    let unfinished = UnfinishedFile::new(&settings.path)?;
    let _video_block = video_block::take_exclusive();
    write_file(
        gpu,
        timeline,
        settings,
        &unfinished.temporary,
        cancel,
        progress,
    )?;
    unfinished.publish()
}

fn validate(timeline: &Timeline, settings: &ExportSettings) -> Result<()> {
    let invalid = |reason: &str| Err(EngineError::InvalidRequest(reason.to_owned()));
    if settings.range.duration() <= MediaTime::ZERO {
        return invalid("пустой диапазон экспорта");
    }
    // Видео 4:2:0 хранит цвет парами пикселей: нечётный размер записать нельзя.
    let PixelSize { width, height } = settings.size;
    if width == 0 || height == 0 || width % 2 == 1 || height % 2 == 1 {
        return invalid("размер кадра должен быть чётным");
    }
    if settings.frame_rate.numerator == 0 || settings.frame_rate.denominator == 0 {
        return invalid("нулевая частота кадров");
    }
    let lost = timeline
        .visual_tracks
        .iter()
        .flat_map(|track| &track.clips)
        .any(|clip| {
            matches!(clip.content, VisualContent::Missing) && clip.range.intersects(settings.range)
        });
    if lost {
        return invalid("на таймлайне есть клипы без исходного файла");
    }
    Ok(())
}

fn write_file(
    gpu: &GpuContext,
    timeline: &Timeline,
    settings: &ExportSettings,
    path: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    let output = format::output_as(path, settings.container.muxer()).map_err(|error| {
        EngineError::Output {
            path: settings.path.clone(),
            reason: error.to_string(),
        }
    })?;
    let mut muxer = Muxer {
        output,
        path: settings.path.clone(),
    };
    // Контейнеры MP4 и MKV хранят заголовок кодека отдельно от кадров.
    let global_header = muxer
        .output
        .format()
        .flags()
        .contains(format::flag::Flags::GLOBAL_HEADER);
    let mut picture = video::VideoTrack::open(&mut muxer, settings, global_header)?;
    let mut sound = match settings.sound {
        SoundTrack::Aac { bit_rate } => Some(audio::SoundWriter::open(
            &mut muxer,
            timeline.audio,
            bit_rate,
            global_header,
        )?),
        SoundTrack::None => None,
    };
    let mut options = Dictionary::new();
    if settings.container != Container::Mkv {
        // Оглавление в начале файла: ролик из сети начинает играть сразу.
        options.set("movflags", "+faststart");
    }
    // Неизвестные контейнеру параметры FFmpeg возвращает обратно: здесь их не бывает.
    let header = muxer.output.write_header_with(options).map(|_| ());
    header.map_err(|error| muxer.failure(error))?;

    let mut renderer = FrameRenderer::new(gpu.clone());
    let mut mixer = AudioMixer::new();
    let frames = frame_count(settings);
    for index in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let inside = settings.frame_rate.frame_start(index);
        let at = settings.range.start.saturating_add(inside);
        let (surface, issues) = picture.render(&mut renderer, timeline, at, settings.size)?;
        reject_issues(issues)?;
        picture.encode(&mut muxer, surface, index)?;
        if let Some(sound) = &mut sound {
            // Звук идёт вровень с картинкой, иначе файл плохо перематывается.
            let until = settings.frame_rate.frame_start(index + 1);
            let until = until.min(settings.range.duration());
            sound.write_until(
                &mut muxer,
                &mut mixer,
                timeline,
                settings.range.start,
                until,
            )?;
        }
        progress((index + 1) as f64 / frames as f64);
    }
    picture.finish(&mut muxer)?;
    if let Some(sound) = &mut sound {
        sound.finish(&mut muxer)?;
    }
    muxer
        .output
        .write_trailer()
        .map_err(|error| muxer.failure(error))
}

/// Число кадров с округлением вверх: последний неполный кадр тоже виден.
fn frame_count(settings: &ExportSettings) -> i64 {
    let duration = settings.range.duration();
    let whole = settings.frame_rate.frame_index(duration);
    if settings.frame_rate.frame_start(whole) < duration {
        whole + 1
    } else {
        whole
    }
}

fn reject_issues(issues: Vec<LayerIssue>) -> Result<()> {
    match issues.into_iter().next() {
        Some(issue) => Err(issue.error),
        None => Ok(()),
    }
}

fn encode_error(error: ffmpeg_next::Error) -> EngineError {
    EngineError::Encode(error.to_string())
}

/// Забирает у кодера всё готовое и пишет в файл.
fn drain(
    muxer: &mut Muxer,
    encoder: &mut encoder::Encoder,
    stream: usize,
    time_base: Rational,
) -> Result<()> {
    loop {
        let mut packet = Packet::empty();
        match encoder.receive_packet(&mut packet) {
            Ok(()) => muxer.write(packet, stream, time_base)?,
            Err(ffmpeg_next::Error::Eof) => return Ok(()),
            Err(ffmpeg_next::Error::Other { errno }) if errno == ffi::EAGAIN => return Ok(()),
            Err(error) => return Err(encode_error(error)),
        }
    }
}
