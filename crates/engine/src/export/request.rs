//! Параметры одного экспорта и проверки, которые нужны до запуска.
use crate::model::per_row::FilledRow;
use crate::model::project::Project;
use crate::model::settings::{FrameRate, FrameSize};
use crate::model::time::TimeRange;
use media_engine::{
    export::{FolderMark, Publishing},
    reshape::SpareSpace,
    time::{Frames, MediaRange, MediaTime},
};
use property::Id;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Звук AAC: при таком потоке стерео неотличимо от исходника на слух.
const AUDIO_BIT_RATE: u32 = 256_000;
/// HEVC даёт ту же картинку примерно при шестидесяти процентах потока H.264.
const HEVC_SAVING: f64 = 0.6;
/// AV1 экономнее HEVC, но аппаратный кодер выигрывает немного.
const AV1_SAVING: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExportContainer {
    Mp4,
    Mov,
    Mkv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExportCodec {
    H264,
    Hevc,
    Av1,
}

/// Файл и кодек, которые работают вместе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFormat {
    pub(super) container: ExportContainer,
    pub(super) codec: ExportCodec,
}

/// Почему файл такого формата не записать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoSuchFormat {
    /// По имени файла контейнера не узнать.
    Container,
    /// Такого кодека в этот контейнер не кладут.
    Codec,
}

impl ExportFormat {
    const fn new(container: ExportContainer, codec: ExportCodec) -> Self {
        Self { container, codec }
    }

    /// Всё, что умеет экспорт. AV1 в MOV не кладут, поэтому такой пары нет. Первый формат открывается где угодно, он и предлагается сразу.
    pub const ALL: [Self; 8] = [
        Self::new(ExportContainer::Mp4, ExportCodec::H264),
        Self::new(ExportContainer::Mp4, ExportCodec::Hevc),
        Self::new(ExportContainer::Mp4, ExportCodec::Av1),
        Self::new(ExportContainer::Mov, ExportCodec::H264),
        Self::new(ExportContainer::Mov, ExportCodec::Hevc),
        Self::new(ExportContainer::Mkv, ExportCodec::H264),
        Self::new(ExportContainer::Mkv, ExportCodec::Hevc),
        Self::new(ExportContainer::Mkv, ExportCodec::Av1),
    ];

    /// Контейнер — по имени файла, кодек — названный или первый подходящий.
    pub(crate) fn for_file(
        target: &Path,
        codec: Option<ExportCodec>,
    ) -> Result<Self, NoSuchFormat> {
        let extension = target.extension().unwrap_or_default();
        let mut known = Self::ALL
            .into_iter()
            .filter(|format| extension.eq_ignore_ascii_case(format.extension()))
            .peekable();
        if known.peek().is_none() {
            return Err(NoSuchFormat::Container);
        }
        known
            .find(|format| codec.is_none_or(|codec| format.codec == codec))
            .ok_or(NoSuchFormat::Codec)
    }

    pub(crate) const fn codec(self) -> ExportCodec {
        self.codec
    }

    pub fn label(self) -> String {
        let container = match self.container {
            ExportContainer::Mp4 => "MP4",
            ExportContainer::Mov => "MOV",
            ExportContainer::Mkv => "MKV",
        };
        let codec = match self.codec {
            ExportCodec::H264 => "H.264",
            ExportCodec::Hevc => "HEVC",
            ExportCodec::Av1 => "AV1",
        };
        format!("{container} · {codec}")
    }

    /// Имя файла с расширением этого формата. Чужое видеорасширение заменяется, а любая
    /// другая точка в имени — часть имени.
    pub fn name_file(self, target: &Path) -> PathBuf {
        let is_video = target.extension().is_some_and(|extension| {
            Self::ALL
                .iter()
                .any(|format| extension.eq_ignore_ascii_case(format.extension()))
        });
        let Some(name) = target.file_name() else {
            return target.to_owned();
        };
        if is_video {
            return target.with_extension(self.extension());
        }
        let mut name = name.to_owned();
        name.push(".");
        name.push(self.extension());
        target.with_file_name(name)
    }

    const fn extension(self) -> &'static str {
        match self.container {
            ExportContainer::Mp4 => "mp4",
            ExportContainer::Mov => "mov",
            ExportContainer::Mkv => "mkv",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportQuality {
    Draft,
    #[default]
    Standard,
    High,
}

impl ExportQuality {
    pub const ALL: [Self; 3] = [Self::Draft, Self::Standard, Self::High];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Standard => "Standard",
            Self::High => "High",
        }
    }

    /// Сколько бит H.264 приходится на один пиксель одного кадра. Для 1080p30 это
    /// около 4, 9 и 19 Мбит/с.
    const fn bits_per_pixel(self) -> f64 {
        match self {
            Self::Draft => 0.07,
            Self::Standard => 0.14,
            Self::High => 0.3,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportAudio {
    #[default]
    Include,
    Muted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExportRequest {
    pub output: PathBuf,
    /// Можно ли заменить то, что там лежит, и какую папку разрешили.
    pub publishing: Publishing,
    pub range: TimeRange,
    pub frame_size: FrameSize,
    pub frame_rate: FrameRate,
    pub format: ExportFormat,
    pub quality: ExportQuality,
    pub audio: ExportAudio,
    /// Чем занять место, если у файла другие пропорции, чем у кадра.
    pub spare: SpareSpace,
    /// Строка таблицы, которую показывает это видео.
    pub row: Option<FilledRow>,
    /// Какой формат кадра выводится. `None` — основной.
    pub frame: Option<Id>,
}

/// Почему экспорт нельзя начинать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportValidationError {
    MissingFileName,
    RangeOutsideDocument,
    /// Цвет хранится по одному на два пикселя, поэтому стороны кадра чётные.
    OddFrameSize,
    MissingFolder,
    /// Готовый файл заменил бы исходник, из которого собран монтаж.
    WouldReplaceSource,
    /// Другая задача ещё пишет или вот-вот начнёт писать этот же файл.
    AlreadyExporting,
    /// Такой файл уже есть, а заменять его не разрешали.
    PlaceTaken,
    /// На месте папки, в которую разрешили писать, теперь другая.
    FolderChanged,
}

/// Стоит ли монтаж на этом файле: путь к нему уже раскрыт. Ходит на диск: под другим именем файл может быть тем же самым.
pub(crate) fn stands_on(project: &Project, existing: &Path) -> bool {
    let sources = project.media_sources().iter();
    sources
        .filter_map(|source| Path::new(source.asset_path()?).canonicalize().ok())
        .any(|source| source == existing)
}

impl ExportRequest {
    /// Сколько кадров будет в файле. Помощник отсчитывает их из того же отрезка и той же частоты тем же счётом.
    pub fn frames_in_file(&self) -> u64 {
        let ratio = self.frame_rate.ratio();
        let part = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
        let rate = media_engine::time::FrameRate {
            numerator: part(ratio.numerator()),
            denominator: part(ratio.denominator()),
        };
        let range = MediaRange::new(
            MediaTime::from_ticks(self.range.start().ticks()),
            MediaTime::from_ticks(self.range.end().ticks()),
        );
        u64::try_from(Frames::of_film(range, rate).count()).unwrap_or_default()
    }

    /// Проверка по документу, без обращения к диску.
    pub fn validate(&self, project: &Project) -> Result<(), ExportValidationError> {
        if self.output.file_name().is_none() {
            return Err(ExportValidationError::MissingFileName);
        }
        if self.range.end() > project.content_duration() {
            return Err(ExportValidationError::RangeOutsideDocument);
        }
        let size = self.frame_size;
        if size.width() % 2 == 1 || size.height() % 2 == 1 {
            return Err(ExportValidationError::OddFrameSize);
        }
        Ok(())
    }

    /// Обе проверки. Ходит на диск.
    pub(crate) fn check(&self, project: &Project) -> Result<(), ExportValidationError> {
        self.validate(project)?;
        self.check_destination(project)
    }

    /// Проверка места на диске: папка есть и та самая, чужой файл и исходники проекта останутся целы. Последнее слово всё равно
    /// за публикацией: пока экспорт ждёт и пишет, место могут занять.
    pub(crate) fn check_destination(&self, project: &Project) -> Result<(), ExportValidationError> {
        self.check_place()?;
        // Файла ещё нет — заменять нечего. Ссылки раскрываются: имя другое, а файл может быть тот же.
        let Ok(existing) = self.output.canonicalize() else {
            return Ok(());
        };
        if stands_on(project, &existing) {
            return Err(ExportValidationError::WouldReplaceSource);
        }
        Ok(())
    }

    /// Только само место: папка есть и та самая, а имя свободно или его разрешили занять. Про исходники не спрашивает. Ходит на диск.
    pub(crate) fn check_place(&self) -> Result<(), ExportValidationError> {
        if !self.output.parent().is_some_and(Path::is_dir) {
            return Err(ExportValidationError::MissingFolder);
        }
        if let (Some(allowed), Some(folder)) = (self.publishing.folder, self.output.parent())
            && !FolderMark::of(folder).is_ok_and(|now| now == allowed)
        {
            return Err(ExportValidationError::FolderChanged);
        }
        // Ссылка в никуда тоже занимает имя.
        if !self.publishing.is_free(&self.output) {
            return Err(ExportValidationError::PlaceTaken);
        }
        Ok(())
    }

    /// Средний поток видео: растёт вместе с размером и частотой кадров.
    pub(super) fn video_bit_rate(&self) -> u64 {
        let pixels = f64::from(self.frame_size.width()) * f64::from(self.frame_size.height());
        let codec = match self.format.codec {
            ExportCodec::H264 => 1.0,
            ExportCodec::Hevc => HEVC_SAVING,
            ExportCodec::Av1 => AV1_SAVING,
        };
        let rate = self.frame_rate.ratio().as_f64();
        (pixels * rate * self.quality.bits_per_pixel() * codec).round() as u64
    }

    pub(super) fn audio_bit_rate(&self) -> Option<u32> {
        match self.audio {
            ExportAudio::Include => Some(AUDIO_BIT_RATE),
            ExportAudio::Muted => None,
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::model::fixtures::{Fixture, FixtureId};
    use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
    use crate::model::time::Time;
    use crate::test_support::DirectEdits;

    pub(in crate::export) fn demo() -> Project {
        Fixture::load(FixtureId::Demo).into_project()
    }

    pub(in crate::export) fn request(project: &Project, output: &str) -> ExportRequest {
        ExportRequest {
            spare: SpareSpace::default(),
            frame: None,
            row: None,
            output: PathBuf::from(output),
            publishing: Publishing::default(),
            range: TimeRange::new(Time::ZERO, project.content_duration()).unwrap(),
            frame_size: FrameSize::new(1920, 1080).unwrap(),
            frame_rate: FrameRate::new(30, 1).unwrap(),
            format: ExportFormat::ALL[0],
            quality: ExportQuality::Standard,
            audio: ExportAudio::Include,
        }
    }

    #[test]
    fn bad_requests_are_refused_with_their_reason() {
        let project = demo();
        let good = request(&project, "/tmp/movie.mp4");
        assert_eq!(good.validate(&project), Ok(()));
        let mut nameless = good.clone();
        nameless.output = PathBuf::from("/");
        assert_eq!(
            nameless.validate(&project),
            Err(ExportValidationError::MissingFileName)
        );
        let mut long = good.clone();
        let after_end = project.content_duration().ticks() + 1;
        long.range = TimeRange::new(Time::ZERO, Time::from_ticks(after_end)).unwrap();
        assert_eq!(
            long.validate(&project),
            Err(ExportValidationError::RangeOutsideDocument)
        );
        let mut odd = good.clone();
        odd.frame_size = FrameSize::new(1921, 1080).unwrap();
        assert_eq!(
            odd.validate(&project),
            Err(ExportValidationError::OddFrameSize)
        );
        let mut lost = good;
        lost.output = PathBuf::from("/nonexistent-folder/movie.mp4");
        assert_eq!(
            lost.check_destination(&project),
            Err(ExportValidationError::MissingFolder)
        );
    }

    #[test]
    fn source_of_the_project_is_never_overwritten_even_through_a_link() {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-export-source-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (source, link) = (folder.join("talk.mp4"), folder.join("link.mp4"));
        std::fs::write(&source, "исходник").unwrap();
        std::os::unix::fs::symlink(&source, &link).unwrap();
        let mut project = Project::new(Default::default());
        let streams = MediaStreams::only(MediaKind::Video);
        let spec = MediaSourceSpec::new("talk", streams, Time::from_ticks(100))
            .with_path(source.to_str().unwrap());
        project.add_source(spec).unwrap();
        let check =
            |path: &Path| request(&demo(), path.to_str().unwrap()).check_destination(&project);
        for path in [&source, &link] {
            assert_eq!(check(path), Err(ExportValidationError::WouldReplaceSource));
        }
        assert_eq!(check(&folder.join("result.mp4")), Ok(()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    const MKV: ExportFormat = ExportFormat::new(ExportContainer::Mkv, ExportCodec::H264);

    #[test]
    fn file_name_always_matches_the_format() {
        let named = |name: &str| MKV.name_file(Path::new(name));
        assert_eq!(named("/v/film"), Path::new("/v/film.mkv"));
        assert_eq!(named("/v/film.MP4"), Path::new("/v/film.mkv"));
        assert_eq!(named("/v/day 1.5"), Path::new("/v/day 1.5.mkv"));
        assert_eq!(named(""), Path::new(""));
    }

    #[test]
    fn bit_rate_follows_picture_size_quality_and_codec() {
        let project = demo();
        let full = request(&project, "/tmp/movie.mp4");
        assert_eq!(full.video_bit_rate(), 8_709_120);
        let mut small = full.clone();
        small.frame_size = FrameSize::new(960, 540).unwrap();
        assert_eq!(small.video_bit_rate() * 4, full.video_bit_rate());
        let mut hevc = full.clone();
        hevc.format = ExportFormat::ALL[1];
        assert!(hevc.video_bit_rate() < full.video_bit_rate());
        let mut high = full.clone();
        high.quality = ExportQuality::High;
        assert!(high.video_bit_rate() > full.video_bit_rate());
    }
}
