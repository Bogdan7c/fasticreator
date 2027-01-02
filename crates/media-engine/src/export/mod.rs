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
//! открывал и закрывал декодеры, кодер подвешивает видеоблок даже без параллельной работы: за этим следит `ff::video_block`, и опоздавшему кодеру отказывают.
//! Поэтому [`ExportCoder`] открывают раньше, чем собирают монтаж. Причина внутри процесса не найдена. После сброса видеоблока Mesa завершает весь процесс
//! (`abort`), а вместе с редактором пропали бы несохранённые правки.
mod audio;
pub(crate) mod coder;
#[cfg(target_os = "linux")]
mod folder;
#[cfg(any(test, not(target_os = "linux")))]
mod folder_elsewhere;
pub(crate) mod muxer;
mod place;
#[cfg(any(test, feature = "test-support"))]
pub mod stand;
pub(crate) mod video;

#[cfg(test)]
mod physics_tests;
#[cfg(test)]
mod tests;

use crate::{
    audio::AudioMixer,
    error::{EngineError, Result},
    journal::{self, ExportStory, Part},
    render::{FrameRenderer, LayerIssue, RenderPace},
    time::{FrameRate, Frames, MediaRange, MediaTime},
    timeline::{PixelSize, Timeline},
};
use coder::PictureCoder as _;
use ffmpeg_next::ffi;
use muxer::{Muxer, drain};
use place::Landed;
pub(crate) use place::UnfinishedFile;
pub use place::{DraftFile, DraftOfAnother, FileId, FileMark, FolderMark, IfTaken, Publishing};
use std::{
    path::PathBuf,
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
    /// На каких условиях готовый файл встаёт на это место.
    pub publishing: Publishing,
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

impl ExportSettings {
    /// Кадры, из которых сложится файл.
    pub fn frames(&self) -> Frames {
        Frames::of_film(self.range, self.frame_rate)
    }
}

impl Container {
    /// Не берёт кодек, хотя FFmpeg за это ручается: в таблице контейнера кодек есть, а на заголовке писатель отказывает (`mov_init`).
    pub(crate) const fn refuses(self, codec: ffi::AVCodecID) -> bool {
        use ffi::AVCodecID::{AV_CODEC_ID_AV1, AV_CODEC_ID_VP8, AV_CODEC_ID_VP9};
        match self {
            Self::Mov => matches!(codec, AV_CODEC_ID_AV1 | AV_CODEC_ID_VP9 | AV_CODEC_ID_VP8),
            Self::Mp4 => matches!(codec, AV_CODEC_ID_VP8),
            Self::Mkv => false,
        }
    }

    /// Хранит ли он заголовок кодека отдельно от кадров.
    pub(crate) fn needs_global_header(self) -> bool {
        let Ok(name) = std::ffi::CString::new(self.muxer()) else {
            return false;
        };
        // SAFETY: имя кончается нулём; описание контейнера статическое, пустое проверяется.
        let flags = unsafe {
            let muxer = ffi::av_guess_format(name.as_ptr(), std::ptr::null(), std::ptr::null());
            if muxer.is_null() { 0 } else { (*muxer).flags }
        };
        flags & ffi::AVFMT_GLOBALHEADER != 0
    }

    /// Имя модуля записи в FFmpeg.
    pub(crate) const fn muxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "matroska",
        }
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

/// Кодер дописал ещё один кадр: работа жива. Ошибка в ответ значит, что продолжать не нужно.
pub(crate) type Step<'a> = &'a mut dyn FnMut() -> Result<()>;

/// Кому рассказывают, как идёт экспорт.
pub trait ExportWatch {
    /// Заведён временный файл. Обычно он пропадает сам, но если процесс упадёт, убирать его придётся тому, кто это услышал.
    fn begun(&mut self, draft: &DraftFile);

    /// Доля готового от 0 до 1.
    fn progress(&mut self, done: f64);

    /// Файл дописан и сейчас встанет на место. `false` — не ставить: пока писали, дело отменили или отобрали право на него.
    /// Спрашивают перед самым переездом, а папку, черновик и место сверяют уже после ответа; кому сверять нечего, тот не отвечает ничего своего.
    fn may_place(&mut self) -> bool {
        true
    }

    /// Готовое встало поверх лежавшего там файла. Кому об этом говорить некому, тот молчит.
    fn replaced(&mut self) {}
}

/// Слушает того, кому нужна одна доля.
struct OnlyProgress<'a>(&'a mut dyn FnMut(f64));

impl ExportWatch for OnlyProgress<'_> {
    fn begun(&mut self, _: &DraftFile) {}

    fn progress(&mut self, done: f64) {
        (self.0)(done);
    }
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
    let errand = ExportErrand::default();
    let coder = ExportCoder::open(&errand, settings)?;
    export_for(
        errand,
        coder,
        gpu,
        timeline,
        settings,
        cancel,
        &mut OnlyProgress(progress),
    )
}

/// Кодер, открытый раньше монтажа. Монтаж собирают вместе с физикой, а она снимает с видео силуэты предметов и закрывает файлы, когда они ей больше не нужны: открывать кодер после этого поздно.
pub struct ExportCoder(Coder);

enum Coder {
    Card(Box<video::VideoTrack>),
    /// Вместо кодера — заранее сжатая картинка: [`stand`].
    #[cfg(any(test, feature = "test-support"))]
    Ready,
}

impl ExportCoder {
    /// Всё, что об экспорте видно без видеокарты: годятся ли настройки и можно ли писать на это место. Зовут раньше всего
    /// долгого и раньше [`Self::open`]: ждать ради ответа о файле незачем, и ответ должен быть о файле, а не о карте. Отказ
    /// журнал получает так же, как отказ кодера.
    pub fn check_destination(errand: &ExportErrand, settings: &ExportSettings) -> Result<()> {
        // Настоящий черновик, тут же убранный: так видно и занятое место, и пропавшую, подменённую или закрытую для записи
        // папку — ровно то, на чём отказала бы сама запись.
        let checked = valid_settings(settings)
            .and_then(|()| UnfinishedFile::on(&settings.path, &settings.publishing).map(drop));
        checked.inspect_err(|error| ExportStory::never_began(errand, error))
    }

    /// Не открылся — журнал узнаёт и об этом: дальше экспорт не пойдёт.
    pub fn open(errand: &ExportErrand, settings: &ExportSettings) -> Result<Self> {
        let opened = valid_settings(settings).and_then(|()| {
            crate::ff::ensure_initialized()?;
            video::VideoTrack::start(&settings.into())
        });
        opened
            .map(|track| Self(Coder::Card(Box::new(track))))
            .inspect_err(|error| ExportStory::never_began(errand, error))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn ready_picture() -> Self {
        Self(Coder::Ready)
    }
}

/// То же, что [`export`], но кодер уже открыт, журнал знает, чья это просьба, а `watch` — ещё и какой файл пишут.
pub fn export_for(
    errand: ExportErrand,
    coder: ExportCoder,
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
    match coder.0 {
        Coder::Card(mut track) => export_by(errand, &source, cancel, watch, |muxer| {
            track.join(muxer)?;
            Ok(*track)
        }),
        #[cfg(any(test, feature = "test-support"))]
        Coder::Ready => stand::export_ready(errand, &source, cancel, watch),
    }
}

/// Весь экспорт, кроме выбора того, кто сжимает картинку: дорожку в готовом файле заводит `open_picture`.
fn export_by<Picture: PictureTrack>(
    errand: ExportErrand,
    source: &Source<'_>,
    cancel: &AtomicBool,
    watch: &mut dyn ExportWatch,
    open_picture: impl FnOnce(&mut Muxer) -> Result<Picture>,
) -> Result<()> {
    let Source {
        timeline, settings, ..
    } = *source;
    let is_valid = validate(timeline, settings);
    // У негодной просьбы кадров не сосчитать.
    let frames = is_valid.as_ref().map_or(0, |()| settings.frames().count());
    let mut story = ExportStory::begin(&errand, frames);
    let outcome = is_valid.and_then(|()| {
        crate::ff::ensure_initialized()?;
        let unfinished = UnfinishedFile::on(&settings.path, &settings.publishing)?;
        watch.begun(unfinished.draft());
        let mut muxer = Muxer::create(&unfinished.way_in(), settings.container, &settings.path)?;
        let picture = open_picture(&mut muxer)?;
        write_file(source, &mut story, muxer, picture, cancel, watch)?;
        if unfinished.publish_when(|| watch.may_place(), cancel)? == Landed::OverAFile {
            watch.replaced();
        }
        Ok(())
    });
    story.end(&outcome);
    outcome
}

fn validate(timeline: &Timeline, settings: &ExportSettings) -> Result<()> {
    valid_settings(settings)?;
    if timeline.loses_clips(settings.range) {
        return Err(EngineError::InvalidRequest(
            "на таймлайне есть клипы без исходного файла".into(),
        ));
    }
    Ok(())
}

/// Можно ли так записать хоть что-нибудь. Монтаж для этого не нужен.
fn valid_settings(settings: &ExportSettings) -> Result<()> {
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
    Ok(())
}

fn write_file(
    source: &Source<'_>,
    story: &mut ExportStory,
    mut muxer: Muxer,
    mut picture: impl PictureTrack,
    cancel: &AtomicBool,
    watch: &mut dyn ExportWatch,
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
    renderer.demand_everything_ready();
    let mut mixer = AudioMixer::new();
    let frames = settings.frames();
    renderer.demand_counted_physics();
    for (index, at) in (0_i64..).zip(frames.moments()) {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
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
        watch.progress((index + 1) as f64 / frames.count() as f64);
    }
    picture.finish(&mut muxer)?;
    if let Some(sound) = &mut sound {
        sound.finish(&mut muxer)?;
    }
    muxer.finish()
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
