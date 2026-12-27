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
//! ВНИМАНИЕ: вызывать [`export`] только в отдельном свежем процессе. В процессе, который до этого
//! открывал и закрывал декодеры, кодер подвешивает видеоблок даже без параллельной работы.
//! Причина внутри процесса не найдена. После сброса видеоблока Mesa завершает весь процесс
//! (`abort`), а вместе с редактором пропали бы несохранённые правки.
mod audio;
pub(crate) mod muxer;
#[cfg(any(test, feature = "test-support"))]
pub mod stand;
pub(crate) mod video;

#[cfg(test)]
mod tests;

use crate::{
    audio::AudioMixer,
    error::{EngineError, Result},
    journal::{self, ExportStory, Part},
    render::{FrameRenderer, LayerIssue, RenderPace},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
};
use muxer::{Muxer, drain};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use trace::{Causes, JobId};

/// По чьей просьбе идёт экспорт. На файл не влияет: по этим номерам журнал связывает его с работой программы.
#[derive(Clone, Copy, Debug, Default)]
pub struct ExportErrand {
    /// Работа в реестре программы. `None` — номер возьмётся новый.
    pub job: Option<JobId>,
    /// Почему экспорт начат. Пусто — неизвестно.
    pub causes: Causes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    Hevc,
    /// Только MP4 и MKV: в MOV этот кодек не кладут.
    Av1,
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
    pub(crate) const fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "matroska",
        }
    }
}

/// Временный файл рядом с целью. Если его не довели до конца, удаляется сам.
pub(crate) struct UnfinishedFile {
    pub(crate) temporary: PathBuf,
    target: PathBuf,
}

/// Куда процесс `process_id` пишет, пока файл `target` не готов. Нужно и тому, кто убирает
/// за упавшим процессом. `None` — в пути нет имени файла.
pub fn unfinished_path(target: &Path, process_id: u32) -> Option<PathBuf> {
    let mut hidden = std::ffi::OsString::from(".");
    hidden.push(target.file_name()?);
    hidden.push(format!(".{process_id}.part"));
    Some(target.with_file_name(hidden))
}

impl UnfinishedFile {
    pub(crate) fn new(target: &Path) -> Result<Self> {
        let temporary = unfinished_path(target, std::process::id())
            .ok_or_else(|| EngineError::InvalidRequest("в пути экспорта нет имени файла".into()))?;
        Ok(Self {
            temporary,
            target: target.to_owned(),
        })
    }

    pub(crate) fn publish(self) -> Result<()> {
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

/// Кто превращает моменты монтажа в картинку файла. Настоящую сжимает видеоблок, а проверкам он недоступен.
trait PictureTrack {
    /// Нарисованный кадр, которого кодер ещё не видел.
    type Drawn;

    fn render(
        &mut self,
        renderer: &mut FrameRenderer,
        timeline: &Timeline,
        at: MediaTime,
        size: PixelSize,
    ) -> Result<(Self::Drawn, Vec<LayerIssue>)>;

    fn encode(&mut self, muxer: &mut Muxer, drawn: Self::Drawn, index: i64) -> Result<()>;

    fn finish(&mut self, muxer: &mut Muxer) -> Result<()>;
}

/// Что записывают и чем рисуют.
#[derive(Clone, Copy)]
struct Source<'a> {
    gpu: &'a gpu::Gpu,
    timeline: &'a Timeline,
    settings: &'a ExportSettings,
}

/// Записывает кусок монтажа в файл. `progress` получает долю готового от 0 до 1.
/// Любой слой со сбоем останавливает экспорт: тихо потерянный клип хуже ошибки.
pub fn export(
    gpu: &gpu::Gpu,
    timeline: &Timeline,
    settings: &ExportSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    export_for(
        ExportErrand::default(),
        gpu,
        timeline,
        settings,
        cancel,
        progress,
    )
}

/// То же, что [`export`], но журнал знает, чья это просьба.
pub fn export_for(
    errand: ExportErrand,
    gpu: &gpu::Gpu,
    timeline: &Timeline,
    settings: &ExportSettings,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    let source = Source {
        gpu,
        timeline,
        settings,
    };
    export_by(errand, &source, cancel, progress, |muxer| {
        video::VideoTrack::open(muxer, &settings.into())
    })
}

/// Весь экспорт, кроме выбора того, кто сжимает картинку: дорожку в готовом файле заводит `open_picture`.
fn export_by<Picture: PictureTrack>(
    errand: ExportErrand,
    source: &Source<'_>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
    open_picture: impl FnOnce(&mut Muxer) -> Result<Picture>,
) -> Result<()> {
    let Source {
        timeline, settings, ..
    } = *source;
    let is_valid = validate(timeline, settings);
    // У негодной просьбы кадров не сосчитать.
    let frames = is_valid.as_ref().map_or(0, |()| frame_count(settings));
    let mut story = ExportStory::begin(&errand, frames);
    let outcome = is_valid.and_then(|()| {
        crate::ff::ensure_initialized()?;
        let unfinished = UnfinishedFile::new(&settings.path)?;
        let mut muxer = Muxer::create(&unfinished.temporary, settings.container, &settings.path)?;
        let picture = open_picture(&mut muxer)?;
        write_file(source, &mut story, muxer, picture, cancel, progress)?;
        unfinished.publish()
    });
    story.end(&outcome);
    outcome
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
    if settings.codec == VideoCodec::Av1 && settings.container == Container::Mov {
        return invalid("AV1 нельзя записать в MOV");
    }
    if settings.frame_rate.numerator == 0 || settings.frame_rate.denominator == 0 {
        return invalid("нулевая частота кадров");
    }
    if timeline.loses_clips(settings.range) {
        return invalid("на таймлайне есть клипы без исходного файла");
    }
    Ok(())
}

fn write_file(
    source: &Source<'_>,
    story: &mut ExportStory,
    mut muxer: Muxer,
    mut picture: impl PictureTrack,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64),
) -> Result<()> {
    let Source {
        gpu,
        timeline,
        settings,
    } = *source;
    let mut sound = match settings.sound {
        SoundTrack::Aac { bit_rate } => Some(audio::SoundWriter::open(
            &mut muxer,
            timeline.audio,
            bit_rate,
        )?),
        SoundTrack::None => None,
    };
    let mut renderer = FrameRenderer::new(gpu.clone(), RenderPace::Offline);
    let mut mixer = AudioMixer::new();
    let frames = frame_count(settings);
    for index in 0..frames {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let inside = settings.frame_rate.frame_start(index);
        let at = settings.range.start.saturating_add(inside);
        let (whole, frame) = story.frame();
        renderer.work_for(frame);
        let (drawn, issues) = picture.render(&mut renderer, timeline, at, settings.size)?;
        reject_issues(issues)?;
        let encoding = Part::start(&journal::ENCODE, frame);
        picture.encode(&mut muxer, drawn, index)?;
        encoding.end();
        if let Some(sound) = &mut sound {
            // Звук идёт вровень с картинкой, иначе файл плохо перематывается.
            let until = settings.frame_rate.frame_start(index + 1);
            let until = until.min(settings.range.duration());
            let mixing = Part::start(&journal::EXPORT_SOUND, frame);
            // Клипы сводят внутри этой части: их время — не её.
            mixer.work().set(mixing.inside.work);
            sound.write_until(
                &mut muxer,
                &mut mixer,
                timeline,
                settings.range.start,
                until,
            )?;
            mixing.end();
        }
        whole.end();
        story.frame_is_written();
        progress((index + 1) as f64 / frames as f64);
    }
    picture.finish(&mut muxer)?;
    if let Some(sound) = &mut sound {
        sound.finish(&mut muxer)?;
    }
    muxer.finish()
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

pub(crate) fn encode_error(error: ffmpeg_next::Error) -> EngineError {
    EngineError::Encode(error.to_string())
}
