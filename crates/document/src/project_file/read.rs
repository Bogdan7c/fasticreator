//! Разбор файла проекта в документ.
//! Порядок проверок здесь важен: сначала шапка (имя формата и версия), потом тело файла,
//! потом значения, и только в конце сборка документа с проверкой связей и номеров.
//! Поэтому неподдерживаемая версия сообщается раньше, чем ошибки полей нового формата,
//! а документ приложения остаётся прежним: частично разобранный файл документом не становится.

// Импортируем работу с файлами: чтение байтов и время последней записи.
use super::belonging::{belonging_of, beside_of, matte_of, numbers_of};
use super::compounds::compound_of;
use super::drawings::{drawing_of, origin_of};
use super::effects::{Shelf, copies_of, effect_kind_of, effects_of};
use super::keyframes::knob_animation_of;
use super::knobs::knob_values_of;
use super::luts::luts_of;
use super::masks::masks_of;
use super::motions::motions_of;
use super::music::{instruments_of, music_of, patterns_of, performance_of};
use super::numbers::Renumbering;
use super::outside::choices_of;
use super::particles::particles_of;
use super::print::FilePrint;
use super::schema::{ClipBlurFile, ClipEndsFile, KeepEndsFile, MotionBlurFile};
use super::schema::{ClipMotionFile, PhysicsFile};
use super::speed::speed_curve_of;
use super::steadiness::steadiness_of;
use super::tables::table_of;
use super::text::text_presentation_of;
use super::tracking::{FollowFile, follow_of, object_of};
use super::{label::CopyLabel, marks::WorkMarks};
use crate::disk;
use crate::file_stamp::ContentMark;
use crate::model::blend::BlendMode;
use crate::model::copies::{Copies, ZoneNumber};
use crate::model::keyframe::StyleParameter;
use crate::model::mask::MaskVector;
use crate::model::motion_blur::{BlurSamples, ClipBlur, MotionBlur, ShutterAngle};
use crate::model::physics::{Grip, Physics};
use crate::model::pins::{PinNumber, PinRecord, Pins};
use crate::model::project::{ClipEnds, EndLengths, EndMarks};
use crate::model::project::{ClipFades, ClipMotion};
use crate::model::repaint::Repaint;
use crate::model::settings::KeepEnds;
use crate::model::shape::{Shape, ShapeBuild, ShapeKind, holds_path};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::{Balance, TrackMix, Volume};
use crate::model::source_color::SourceColor;
use crate::model::speech_fixes::SpeechFix;
use crate::model::text::TextPresentation;
use effect_catalog::Role;
// Импортируем путь: причины отказа называют файл.
use std::path::{Path, PathBuf};
// Импортируем системное время: время сохранения берётся у файла.
use std::time::SystemTime;

// Импортируем вид анимации и свойства клипа.
use crate::model::clip_style::{ClipStyle, CropInsets};
// Импортируем причину отказа модели.
use crate::model::error::ModelError;
// Импортируем виды идентификаторов: значение из файла заворачивается в тип вида.
use crate::model::identity::{ProjectId, ProjectIdentity};
use crate::model::ids::{
    ClipId, CompoundId, LinkGroupId, MarkerId, MediaId, TrackId, TransitionId,
};
use crate::model::mask::MaskOwner;
// Импортируем маркер и его реестр в документе.
// Импортируем вид содержимого источника.
use crate::model::media::MediaStreams;
use crate::model::media::{KnownContent, MediaKind};
// Импортируем типы документа.
use crate::model::creative::Joint;
use crate::model::project::{ClipContent, ClipOpError, Project, TrackKind};
// Импортируем сборку документа из описания.
use crate::model::project::restore::{
    ClipRestore, MarkerRestore, MontageRestore, ProjectRestore, RestoreError, Restored,
    SourceRestore, TrackRestore, TransitionRestore,
};
// Импортируем точную дробь: скорость и частота кадров читаются дробью.
use crate::model::rational::Rational;
// Импортируем настройки проекта.
use crate::model::settings::{AudioSettings, FrameRate, FrameSize, ProjectSettings};
use crate::model::window_view::WindowView;
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Импортируем причину отказа чтения.
use super::error::LoadError;
use super::formats::{format_of, places_of, size_of, zone_of};
use super::keyframes::{legacy_animation_of, style_animation_of};
use super::labels::label_of;
use super::numbers::Number;
use crate::model::project::Formats;
// Импортируем структуры файла и его константы.
use super::schema::{
    ClipContentFile, ClipFile, CopiesFile, FORMAT_NAME, FORMAT_VERSION, FORMER_FORMAT_NAMES,
    FileEnvelope, FileHeader, FrameSizeFile, IdentityFile, MarkerFile, MediaKindFile,
    MediaStreamsFile, PinsFile, ProjectFile, RangeFile, RationalFile, SettingsFile, SoundRoleFile,
    SourceFile, SpeechFixFile, StyleFile, TrackFile, TrackKindFile, TransitionFile,
};
use super::variants::{Variants, variants_of};
use super::view::ViewFile;

// Сколько знаков чужого имени формата попадает в сообщение об отказе.
// Ограничение нужно, чтобы чужой файл не напечатал в интерфейсе мегабайтную строку.
const MAX_REPORTED_FORMAT_LENGTH: usize = 32;

// Документ, прочитанный с диска: сам документ и факты окружения, которые в документ не пишутся.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProject {
    // Прочитанный документ: он уже проверен целиком.
    pub document: Project,
    /// Клипы, которые в файле держались друг за друга по кругу: их пришлось отпустить.
    pub untied: Vec<ClipId>,
    /// Рабочие ветки проекта.
    pub variants: Variants,
    /// Личность проекта. `None` — файл записан раньше, чем они появились, или документ записали без неё.
    pub identity: Option<ProjectIdentity>,
    /// Как на проект смотрели, когда его записывали.
    pub view: WindowView,
    /// Какая работа в файле лежит.
    pub marks: WorkMarks,
    /// Пометка «это копия», о каком бы месте она ни говорила.
    pub copy: Option<CopyLabel>,
    // Время последней успешной записи файла: оно берётся у файла, а не у часов отрисовки.
    pub written_at: Option<SystemTime>,
    /// Источники, файлы которых недоступны, во всех ветках: из документа они не выбрасываются.
    pub lost_files: Vec<LostFile>,
    /// Что лежало в файле: по этому его потом узнают.
    pub print: FilePrint,
    /// Прежние файлы проекта, рядом с которыми осталась его посчитанная физика.
    pub physics_left_at: Vec<PathBuf>,
}

// Читаем проект с диска.
pub fn load_document(path: &Path) -> Result<LoadedProject, LoadError> {
    let (decoded, print) = read_record(path)?;
    let Decoded {
        document,
        untied,
        variants,
        identity,
        view,
        marks,
        copy,
        physics_left_at,
        is_current_version: _,
    } = decoded;
    // Время сохранения берём у самого файла.
    // Если метаданные недоступны, время остаётся неизвестным: выдумывать его нельзя.
    let written_at = disk::metadata(path)
        // Отсутствие метаданных не мешает открыть документ.
        .ok()
        // Из метаданных нужно именно время последнего изменения.
        .and_then(|metadata| metadata.modified().ok());
    // Отмечаем источники, файлы которых недоступны.
    let mut lost: Vec<_> = lost_files(&document).collect();
    // Файл могли принести и в одну лишь ветку.
    for variant in &variants.list {
        lost.extend(lost_files(&variant.document));
    }
    lost.sort_unstable();
    lost.dedup();
    // Отдаём документ вместе с фактами окружения.
    Ok(LoadedProject {
        // Проверенный документ.
        document,
        untied,
        variants,
        identity,
        view,
        marks,
        copy,
        // Время записи файла.
        written_at,
        // Источники без доступного файла.
        lost_files: lost,
        print,
        physics_left_at,
    })
}

/// То же без фактов окружения.
/// Отпечаток снят с тех же байтов, из которых собран документ: второе чтение застало бы уже другие.
pub(super) fn read_record(path: &Path) -> Result<(Decoded, FilePrint), LoadError> {
    // Читаем файл целиком: разбор целого текста даёт точные позиции ошибок.
    let bytes = disk::read(path)
        // Причина отказа чтения остаётся типизированной: интерфейс сам подберёт слова.
        .map_err(|error| LoadError::Read {
            // Путь, по которому читали файл.
            path: path.to_path_buf(),
            // Вид отказа ввода-вывода.
            kind: error.kind(),
        })?;
    // Разбираем документ без обращения к диску. Отпечаток считают рядом: открытия большого проекта он не удлиняет.
    std::thread::scope(|scope| {
        let printing = std::thread::Builder::new()
            .name("file-print".to_owned())
            .spawn_scoped(scope, || FilePrint::of(&bytes));
        let decoded = decode_record(&bytes, Reads::Everything)?;
        let print = printing.ok().and_then(|printing| printing.join().ok());
        // Второго потока система могла и не дать: тогда считают здесь же.
        Ok((decoded, print.unwrap_or_else(|| FilePrint::of(&bytes))))
    })
}

/// Разбирает файл, у которого все номера заменены по правилу `numbers`: такой документ можно влить в
/// другой.
pub fn decode_renumbered(bytes: &[u8], numbers: Renumbering) -> Result<Project, LoadError> {
    numbers.during(|| decode(bytes))
}

// Разбираем байты файла в документ.
pub fn decode(bytes: &[u8]) -> Result<Project, LoadError> {
    decode_record(bytes, Reads::MainOnly).map(|decoded| decoded.document)
}

/// Что из файла нужно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reads {
    Everything,
    /// Один главный документ: ветки шаблону и помощнику ни к чему.
    MainOnly,
}

/// Всё, что рассказал файл.
pub(super) struct Decoded {
    pub(super) document: Project,
    pub(super) untied: Vec<ClipId>,
    pub(super) variants: Variants,
    pub(super) identity: Option<ProjectIdentity>,
    pub(super) view: WindowView,
    pub(super) marks: WorkMarks,
    pub(super) copy: Option<CopyLabel>,
    /// Записан ли файл этой версией формата, а не прежней.
    pub(super) is_current_version: bool,
    pub(super) physics_left_at: Vec<PathBuf>,
}

fn decode_record(bytes: &[u8], reads: Reads) -> Result<Decoded, LoadError> {
    // Читаем шапку: имя формата и версию.
    let header: FileHeader = serde_json::from_slice(bytes)
        // Повреждённый текст сообщается с позицией.
        .map_err(malformed)?;
    // Чужой файл должен быть узнан, а не разобран наугад.
    // Принимаем прежнюю подпись без изменения версии и проверок содержимого документа.
    if header.format != FORMAT_NAME && !FORMER_FORMAT_NAMES.contains(&header.format.as_str()) {
        return Err(LoadError::NotAProjectFile {
            // В сообщение попадает только начало строки из файла.
            found: shorten_format(&header.format),
        });
    }
    // Версия без номера (ноль) и версия новее нашей не читаются.
    if header.version == 0 || header.version > FORMAT_VERSION {
        return Err(LoadError::UnsupportedVersion {
            // Версия, записанная в файле.
            found: header.version,
            // Версия, которую понимает приложение.
            supported: FORMAT_VERSION,
        });
    }
    // Разбираем тело файла целиком после проверки шапки.
    let envelope: FileEnvelope = serde_json::from_slice(bytes).map_err(malformed)?;
    // Испорченная запись о личности — не повод отнимать у человека проект: он получит новую.
    let identity = envelope.identity.as_ref().and_then(identity_of);
    // До версии 51 качество просмотра лежало среди настроек проекта.
    let former = envelope.project.settings.preview_quality;
    let view = envelope.view.unwrap_or(ViewFile {
        preview_quality: former.unwrap_or_default(),
    });
    let left_at = envelope.physics_left_at;
    let Restored { document, untied } = restored_of(envelope.project)?;
    let written = envelope.variants.filter(|_| reads == Reads::Everything);
    let variants = match written {
        Some(written) if !written.list.is_empty() => {
            // Отличия отсчитаны от записи главной ветки, какой она лежит в этом самом файле.
            let main: ProjectOnly = serde_json::from_slice(bytes).map_err(malformed)?;
            variants_of(written, &main.project, &document, document_of)?
        }
        Some(written) => variants_of(written, &serde_json::Value::Null, &document, document_of)?,
        None => Variants::default(),
    };
    Ok(Decoded {
        document,
        untied,
        variants,
        identity,
        view: view.into(),
        marks: envelope.marks,
        copy: envelope.copy,
        physics_left_at: left_at.into_iter().map(PathBuf::from).collect(),
        is_current_version: header.version == FORMAT_VERSION && header.format == FORMAT_NAME,
    })
}

/// Запись главной ветки как есть.
#[derive(serde::Deserialize)]
struct ProjectOnly {
    project: serde_json::Value,
}

fn document_of(file: ProjectFile) -> Result<Project, LoadError> {
    restored_of(file).map(|restored| restored.document)
}

fn restored_of(file: ProjectFile) -> Result<Restored, LoadError> {
    // Превращаем описание файла в описание документа: здесь проверяются отдельные значения.
    let parts = restore_parts(file)?;
    // Собираем документ: здесь проверяются связи, диапазоны и занятые номера.
    Project::restore_telling(parts).map_err(LoadError::Restore)
}

fn identity_of(file: &IdentityFile) -> Option<ProjectIdentity> {
    Some(ProjectIdentity {
        id: ProjectId::parse(&file.id)?,
        copied_from: file.copied_from.as_deref().and_then(ProjectId::parse),
    })
}

/// Источник, до файла которого не дотянуться. Путь у каждой ветки свой, и одного номера источника мало.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LostFile {
    pub media: MediaId,
    /// `None` — где лежит материал, не записано вовсе.
    pub path: Option<String>,
}

/// Источники документа, до файлов которых не дотянуться. Из документа они не выбрасываются.
fn lost_files(document: &Project) -> impl Iterator<Item = LostFile> {
    let sources = document.media_sources().iter();
    let lost = sources.filter(|source| {
        let path = source.asset_path().map(Path::new);
        path.is_none_or(|path| !disk::exists(path).unwrap_or(false))
    });
    lost.map(|source| LostFile {
        media: source.id(),
        path: source.asset_path().map(str::to_owned),
    })
}

/// То же номерами источников.
pub fn unresolved_sources(document: &Project) -> Vec<MediaId> {
    lost_files(document).map(|lost| lost.media).collect()
}

// Превращаем описание файла в описание документа.
fn restore_parts(file: ProjectFile) -> Result<ProjectRestore, LoadError> {
    let shelf = Shelf {
        luts: luts_of(file.luts)?,
        copies: copies_of(file.effects),
    };
    // Собираем описание целиком: отказ на любом шаге отменяет разбор.
    Ok(ProjectRestore {
        // Настройки проекта читаются с проверкой значений.
        settings: settings_of(file.settings)?,
        formats: Formats::restored(
            file.safe_zone.as_ref().and_then(zone_of),
            file.formats
                .iter()
                .map(format_of)
                .collect::<Result<_, _>>()?,
        ),
        // Источники документа.
        sources: file
            .sources
            .iter()
            .map(|source| source_of(source, &shelf))
            .collect::<Result<_, _>>()?,
        montage: montage_of(&file.tracks, &file.markers, &file.transitions, &shelf)?,
        compounds: file
            .compounds
            .iter()
            .map(|compound| compound_of(compound, &shelf))
            .collect::<Result<_, _>>()?,
        speech_fixes: file
            .speech_fixes
            .iter()
            .map(speech_fix_of)
            .collect::<Result<_, _>>()?,
        objects: file
            .objects
            .iter()
            .map(object_of)
            .collect::<Result<_, _>>()?,
        tables: file.tables.iter().map(table_of).collect::<Result<_, _>>()?,
        instruments: instruments_of(&file.instruments)?,
        patterns: patterns_of(&file.patterns)?,
        music: music_of(file.music.as_ref())?,
        next_number: file.next_number.map(Number::get),
    })
}

fn speech_fix_of(file: &SpeechFixFile) -> Result<(MediaId, SpeechFix), LoadError> {
    let [start, end] = [file.start_ticks, file.end_ticks].map(Time::from_ticks);
    let fix = SpeechFix::new(start, end, &file.text).ok_or(LoadError::BrokenSpeechFix)?;
    Ok((MediaId::from(file.source), fix))
}

/// Читает один монтаж. Связи между его объектами проверит `Project::restore`.
pub(super) fn montage_of(
    tracks: &[TrackFile],
    markers: &[MarkerFile],
    transitions: &[TransitionFile],
    shelf: &Shelf,
) -> Result<MontageRestore, LoadError> {
    Ok(MontageRestore {
        tracks: tracks
            .iter()
            .map(|track| track_of(track, shelf))
            .collect::<Result<_, _>>()?,
        markers: markers.iter().map(marker_of).collect(),
        transitions: transitions
            .iter()
            // Край клипа до версии 24 тоже был переходом. Теперь это движение самого клипа.
            .filter(|file| file.outgoing.is_some() && file.incoming.is_some())
            .map(|transition| transition_of(transition, shelf))
            .collect::<Result<_, _>>()?,
    })
}

// Читаем настройки проекта.
fn settings_of(file: SettingsFile) -> Result<ProjectSettings, LoadError> {
    // Размер кадра проверяется своим конструктором.
    let frame_size = FrameSize::new(file.frame_size.width, file.frame_size.height)
        // Отказ модели переносится в причину чтения.
        .map_err(LoadError::Value)?;
    let material_frame = file.material_frame.as_ref().map(size_of).transpose()?;
    // Частота кадров читается точной дробью.
    let frame_rate = FrameRate::new(file.frame_rate.numerator, file.frame_rate.denominator)
        // Нулевая частота кадров отклоняется моделью.
        .map_err(LoadError::Value)?;
    // Параметры звука проверяются своим конструктором.
    let audio = AudioSettings::new(file.audio.sample_rate_hz, file.audio.channels)
        // Вырожденный звуковой формат отклоняется моделью.
        .map_err(LoadError::Value)?
        .with_master(Volume::from_db(file.audio.master_db))
        .with_ceiling(Volume::from_db(file.audio.ceiling_db));
    // Собираем проверенные настройки.
    Ok(ProjectSettings::new(frame_size, frame_rate, audio)
        .with_keep_ends(match file.keep_ends {
            KeepEndsFile::Graphics => KeepEnds::Graphics,
            KeepEndsFile::Everything => KeepEnds::Everything,
            KeepEndsFile::Nothing => KeepEnds::Nothing,
        })
        .with_motion_blur(motion_blur_of(file.motion_blur))
        .with_material_frame(material_frame.unwrap_or(frame_size)))
}

fn clip_ends_of(file: Option<ClipEndsFile>) -> ClipEnds {
    // Отрицательная длина отметки увела бы ключи за край клипа.
    let length = |ticks: i64| Time::from_ticks(ticks.max(0));
    match file {
        None => ClipEnds::ByKind,
        Some(ClipEndsFile::Loose) => ClipEnds::Loose,
        Some(ClipEndsFile::Auto) => ClipEnds::Kept(EndMarks::Auto),
        Some(ClipEndsFile::Placed {
            entrance_ticks,
            exit_ticks,
        }) => ClipEnds::Kept(EndMarks::Placed(EndLengths {
            entrance: length(entrance_ticks),
            exit: length(exit_ticks),
        })),
    }
}

fn motion_blur_of(file: MotionBlurFile) -> MotionBlur {
    MotionBlur {
        enabled: file.enabled,
        angle: ShutterAngle::new(file.shutter),
        samples: BlurSamples::new(file.samples),
    }
}

fn clip_blur_of(file: Option<ClipBlurFile>) -> ClipBlur {
    match file {
        None => ClipBlur::ByProject,
        Some(ClipBlurFile::Off) => ClipBlur::Off,
        Some(ClipBlurFile::Shutter(degrees)) => ClipBlur::Own(ShutterAngle::new(degrees)),
    }
}

// Читаем медиаисточник.
fn source_of(file: &SourceFile, shelf: &Shelf) -> Result<SourceRestore, LoadError> {
    // Собираем описание источника: значения проверит сборка документа.
    Ok(SourceRestore {
        // Идентификатор источника заворачивается в тип вида.
        id: MediaId::from(file.id),
        // Имя источника для библиотеки.
        name: file.name.clone(),
        // Вид содержимого.
        kind: media_kind_of(file.kind),
        // Потоки материала или вывод из вида у файла прежнего формата.
        streams: Some(streams_of(file)),
        // Длительность материала в тиках.
        duration: Time::from_ticks(file.duration_ticks),
        // Геометрия проходит тот же конструктор, что и frame size холста.
        frame_size: source_frame_size_of(file.frame_size.as_ref())?,
        frame_rate: file
            .frame_rate
            .as_ref()
            .map(|rate| FrameRate::new(rate.numerator, rate.denominator))
            .transpose()
            .map_err(LoadError::Value)?,
        still: file.still,
        color: source_color_of(file.color_profile.as_deref())?,
        corrections: effects_of(&file.corrections, &[], shelf)?,
        // Путь к файлу материала, если он записан.
        asset_path: file.path.clone(),
        content: KnownContent::read(file.content.as_deref(), file.first_content.as_deref()),
    })
}

/// Испорченная примета — то же, что неизвестная: снимут её заново, и терять из-за неё проект незачем.
pub(super) fn mark_of(text: Option<&str>) -> Option<ContentMark> {
    text?.parse().ok()
}

/// Неизвестное имя — отказ: молча показать съёмку серой хуже, чем назвать причину.
fn source_color_of(key: Option<&str>) -> Result<SourceColor, LoadError> {
    let Some(key) = key else {
        return Ok(SourceColor::AsRecorded);
    };
    color::Profile::from_key(key)
        .map(SourceColor::Profile)
        .ok_or_else(|| LoadError::UnknownColorProfile {
            key: key.to_owned(),
        })
}

// Читаем optional geometry видеопотока, не подменяя её настройками холста.
fn source_frame_size_of(file: Option<&FrameSizeFile>) -> Result<Option<FrameSize>, LoadError> {
    // Старый файл не обязан знать пропорции source.
    let Some(file) = file else {
        return Ok(None);
    };
    // Нулевой размер отклоняется типизированной ошибкой модели.
    let frame_size = FrameSize::new(file.width, file.height).map_err(LoadError::Value)?;
    // Возвращаем подтверждённую геометрию video source.
    Ok(Some(frame_size))
}

// Читаем потоки материала: у файла без поля их выводит основной вид.
fn streams_of(file: &SourceFile) -> MediaStreams {
    // Записанные потоки возвращаются как есть.
    match file.streams {
        // Файл нового вида описывает потоки явно.
        Some(streams) => streams_file_of(streams),
        // Файл прежнего вида описывает источник одним видом материала.
        None => MediaStreams::only(media_kind_of(file.kind)),
    }
}

pub(super) const fn streams_file_of(streams: MediaStreamsFile) -> MediaStreams {
    MediaStreams {
        video: streams.video,
        audio: streams.audio,
    }
}

// Читаем вид содержимого источника.
fn media_kind_of(kind: MediaKindFile) -> MediaKind {
    // Сопоставляем слово в файле виду содержимого.
    match kind {
        // Видеоматериал.
        MediaKindFile::Video => MediaKind::Video,
        // Звуковой материал.
        MediaKindFile::Audio => MediaKind::Audio,
    }
}

// Читаем дорожку.
fn track_of(file: &TrackFile, shelf: &Shelf) -> Result<TrackRestore, LoadError> {
    // Собираем описание дорожки вместе с клипами.
    Ok(TrackRestore {
        // Идентификатор дорожки заворачивается в тип вида.
        id: TrackId::from(file.id),
        // Вид дорожки.
        kind: track_kind_of(file.kind),
        // Подпись дорожки.
        name: file.name.clone(),
        // Видимость дорожки.
        visible: file.visible,
        // Запрет правок клипов дорожки.
        locked: file.locked,
        // Приглушение звука дорожки.
        muted: file.muted,
        mix: TrackMix {
            volume: Volume::from_db(file.volume_db),
            balance: Balance::from_percent(file.balance),
            solo: file.solo,
            role: file.role.map_or(RoleChoice::Guessed, |role| {
                RoleChoice::Chosen(match role {
                    SoundRoleFile::Voice => SoundRole::Voice,
                    SoundRoleFile::Music => SoundRole::Music,
                    SoundRoleFile::Effects => SoundRole::Effects,
                })
            }),
            ducking: Ducking::from_db(file.ducking_db),
        },
        effects: effects_of(&file.effects, &[], shelf)?,
        // Клипы дорожки: каждый читается с проверкой значений.
        clips: file
            .clips
            .iter()
            .map(|clip| clip_of(clip, shelf))
            .collect::<Result<Vec<_>, _>>()?,
    })
}

// Читаем вид дорожки.
fn track_kind_of(kind: TrackKindFile) -> TrackKind {
    // Сопоставляем слово в файле виду дорожки.
    match kind {
        // Основная видеодорожка.
        TrackKindFile::Video => TrackKind::Video,
        // Дорожка подписей.
        TrackKindFile::Text => TrackKind::Text,
        // Звуковая дорожка.
        TrackKindFile::Audio => TrackKind::Audio,
    }
}

// Читаем клип.
pub(super) fn clip_of(file: &ClipFile, shelf: &Shelf) -> Result<ClipRestore, LoadError> {
    // Диапазон нужен и для проверки clip-local ключей: дальше он переносится без пересчёта.
    let timeline = range_of(file.timeline)?;
    let mut style = style_of(&file.style);
    let is_led = file.path_link.is_some();
    let keyframes = if file.animation.is_empty() && file.path.is_empty() && !is_led {
        legacy_animation_of(&file.keyframes, &style)?
    } else {
        {
            let link = file.path_link.as_ref();
            style_animation_of(&file.animation, &file.path, file.path_repeat, link)?
        }
    };
    // До появления пути оси всегда жили порознь: их ключи остаются на своих местах.
    let has_axis_keys = |parameter: &StyleParameter| keyframes.track(*parameter).is_some();
    style.separate_axes |= StyleParameter::PLACE.iter().any(has_axis_keys);
    style.separate_axes &= !keyframes.path().is_animated();
    keyframes
        .validate_duration(timeline.duration())
        .map_err(LoadError::Keyframe)?;
    // Собираем описание клипа.
    Ok(ClipRestore {
        // Идентификатор клипа заворачивается в тип вида.
        id: ClipId::from(file.id),
        // Подпись клипа.
        name: file.name.clone(),
        // Содержимое: ссылка на источник или собственный текст проекта.
        content: content_of(&file.content)?,
        // Отсутствующее поле compatible со старым text-клипом и будет выведено моделью.
        text_presentation: text_presentation_of_clip(file)?,
        // Поток источника: отсутствующее поле оставляет вывод дорожкой при сборке.
        stream: file.stream.map(media_kind_of),
        // Диапазон на таймлайне проверяется конструктором интервала.
        timeline,
        // Точка входа в материал источника.
        source_start: Time::from_ticks(file.source_start_ticks),
        // Скорость читается точной дробью: значение из файла не проходит через число с плавающей точкой.
        speed: speed_curve_of(file.speed, &file.speed_points)?,
        speed_rendering: file.speed_rendering.into(),
        motion: match file.motion {
            ClipMotionFile::Forward => ClipMotion::Forward,
            ClipMotionFile::Reverse => ClipMotion::Reverse,
            ClipMotionFile::Hold => ClipMotion::Hold,
        },
        enabled: !file.disabled,
        voice_care: VoiceCare::default()
            .with_evenness(file.voice_evenness)
            .with_cleaning(file.voice_cleaning),
        fades: ClipFades::new(
            Time::from_ticks(file.fades.in_ticks),
            Time::from_ticks(file.fades.out_ticks),
        ),
        motions: motions_of(&file.motions, shelf)?,
        ends: clip_ends_of(file.ends),
        blur: clip_blur_of(file.blur),
        // Свойства клипа из инспектора.
        style,
        // Ключи проверяются отдельно: отрицательное время и дубликаты не становятся документом.
        keyframes,
        // Каждый typed instance несёт свой ID, enabled-state и конкретные параметры provider.
        effects: effects_of(&file.effects, &file.effect_folders, shelf)?,
        // Метка связи с другими экземплярами того же материала.
        masks: masks_of(&file.masks, MaskOwner::Clip)?,
        silhouette: masks_of(&file.silhouette, MaskOwner::Silhouette)?,
        follow: file.follow.as_ref().map(follow_of).transpose()?,
        belonging: file.belongs_to.as_ref().map(belonging_of).transpose()?,
        beside: file.beside.as_ref().map(beside_of).transpose()?,
        matte: file.matte.as_ref().map(matte_of),
        pins: file
            .pins
            .as_ref()
            .map(pins_of)
            .transpose()?
            .unwrap_or_default(),
        copies: file.copies.as_ref().map(repeats_of).transpose()?,
        physics: file.physics.as_ref().map(physics_of).transpose()?,
        repaint: Repaint::restored(
            knob_values_of(&file.repaint.values)?,
            knob_animation_of(&file.repaint.animation)?,
        ),
        outside: choices_of(&file.outside)?,
        // Содержимого без длины не бывает: такую копию показываем как есть.
        content_length: file
            .content_ticks
            .filter(|ticks| *ticks > 0)
            .map(Time::from_ticks),
        steadiness: file.steadiness.as_ref().map(steadiness_of),
        frames: places_of(&file.formats)?,
        link: file.link.map(LinkGroupId::from),
    })
}

fn repeats_of(file: &CopiesFile) -> Result<Copies, LoadError> {
    Ok(Copies::restored(
        &knob_values_of(&file.values)?,
        knob_animation_of(&file.animation)?,
        file.guide.iter().copied().map(ClipId::from).collect(),
        file.zones.iter().filter_map(|number| {
            let zone = ZoneNumber::new(*number)?;
            Some((zone, label_of(*number, &file.zone_labels)))
        }),
    ))
}

fn physics_of(file: &PhysicsFile) -> Result<Physics, LoadError> {
    let mut physics = Physics::restored(
        &knob_values_of(&file.values)?,
        knob_animation_of(&file.animation)?,
        file.named.iter().copied().map(ClipId::from).collect(),
    );
    for (end, grip) in &file.grips {
        let [x, y] = grip.spot;
        let grip = Grip {
            pieces: grip.pieces.iter().copied().map(ClipId::from).collect(),
            spot: MaskVector::new(x, y),
        };
        physics.set_grip(*end, Some(grip));
    }
    physics.set_sound(file.sound.map(MediaId::from));
    let on_keys = file.on_keys_from_ticks.filter(|from| *from >= 0);
    physics.set_on_keys(on_keys.map(Time::from_ticks));
    Ok(physics)
}

fn pins_of(file: &PinsFile) -> Result<Pins, LoadError> {
    let pins = file.rests.iter().filter_map(|(number, [x, y])| {
        Some(PinRecord {
            number: PinNumber::new(*number)?,
            rest: MaskVector::new(*x, *y),
            label: label_of(*number, &file.labels),
        })
    });
    Ok(Pins::restored(
        pins,
        knob_values_of(&file.values)?,
        knob_animation_of(&file.animation)?,
    ))
}

fn text_presentation_of_clip(file: &ClipFile) -> Result<Option<TextPresentation>, LoadError> {
    let (Some(presentation), ClipContentFile::Text { text }) =
        (&file.text_presentation, &file.content)
    else {
        return Ok(None);
    };
    let presentation = text_presentation_of(presentation, text)?;
    presentation
        .keyframes()
        .validate_duration(range_of(file.timeline)?.duration())
        .map_err(LoadError::Keyframe)?;
    Ok(Some(presentation))
}

pub(super) fn transition_of(
    file: &TransitionFile,
    shelf: &Shelf,
) -> Result<TransitionRestore, LoadError> {
    let [outgoing, incoming] = [file.outgoing, file.incoming].map(|id| id.map(ClipId::from));
    let joint = match (outgoing, incoming) {
        (Some(outgoing), Some(incoming)) => Joint::Cut { outgoing, incoming },
        (None, Some(clip)) => Joint::Entrance(clip),
        (Some(clip), None) => Joint::Exit(clip),
        (None, None) => {
            let refusal = RestoreError::ClipRejected(ClipOpError::TransitionBoundaryInvalid);
            return Err(LoadError::Restore(refusal));
        }
    };
    Ok(TransitionRestore {
        id: TransitionId::from(file.id),
        joint,
        duration: Time::from_ticks(file.duration_ticks),
        kind: effect_kind_of(&file.kind, Role::Cut, shelf)?,
    })
}

// Читаем содержимое клипа.
fn content_of(content: &ClipContentFile) -> Result<ClipContent, LoadError> {
    // Сопоставляем вариант файла содержимому клипа.
    Ok(match content {
        // Медиаклип ссылается на источник по идентификатору.
        ClipContentFile::Media { source } => ClipContent::Media(MediaId::from(*source)),
        // Текстовый клип хранит собственный текст проекта.
        ClipContentFile::Text { text } => ClipContent::Text {
            // Текст клипа.
            text: text.clone(),
        },
        ClipContentFile::Shape {
            shape,
            values,
            animation,
            drawing,
            origin,
            start_follow,
            end_follow,
            fits,
        } => {
            let kind = ShapeKind::from_key(shape);
            let kind = kind.ok_or_else(|| LoadError::UnknownShape(shape.clone()))?;
            let (values, keyframes) = (knob_values_of(values)?, knob_animation_of(animation)?);
            if kind.build() == ShapeBuild::Path && !holds_path(&values) {
                return Err(LoadError::BrokenPath);
            }
            let tie = |file: &Option<Box<FollowFile>>| file.as_deref().map(follow_of).transpose();
            let ties = [tie(start_follow)?, tie(end_follow)?];
            let mut shape = Shape::restored(kind, values, keyframes)
                .with_ties(ties)
                .with_wraps(numbers_of(fits));
            if kind == ShapeKind::Drawing {
                let origin = origin.as_ref().map(origin_of).transpose()?;
                shape = shape
                    .with_outlines(drawing_of(drawing)?)
                    .with_origin(origin);
            }
            ClipContent::Shape(Box::new(shape))
        }
        ClipContentFile::Force => ClipContent::Force,
        ClipContentFile::Matter => ClipContent::Matter,
        ClipContentFile::Particles { particles } => {
            ClipContent::Simulation(Box::new(particles_of(particles)?))
        }
        ClipContentFile::Adjustment => ClipContent::Adjustment,
        ClipContentFile::Group { folded } => ClipContent::Group { is_folded: *folded },
        ClipContentFile::Compound { compound } => {
            ClipContent::Compound(CompoundId::from(*compound))
        }
        ClipContentFile::Instrument { performance } => {
            ClipContent::Instrument(Box::new(performance_of(performance)?))
        }
    })
}

// Читаем полуоткрытый интервал времени.
fn range_of(file: RangeFile) -> Result<TimeRange, LoadError> {
    // Интервал проверяется своим конструктором: отрицательное начало и пустой интервал отклоняются.
    TimeRange::new(
        // Начало интервала.
        Time::from_ticks(file.start_ticks),
        // Конец интервала.
        Time::from_ticks(file.end_ticks),
    )
    // Отказ модели переносится в причину чтения.
    .map_err(LoadError::Value)
}

// Читаем точную дробь.
pub(super) fn rational_of(file: RationalFile) -> Result<Rational, LoadError> {
    // Дробь сокращается: 2500/2000 и 5/4 в документе неразличимы.
    Rational::new(file.numerator, file.denominator)
        // Нулевой знаменатель дробь не задаёт: это недопустимое значение файла.
        .ok_or(LoadError::Value(ModelError::ZeroDivisor))
}

// Читаем свойства клипа.
pub(super) fn style_of(file: &StyleFile) -> ClipStyle {
    let finite = |part: f32| if part.is_finite() { part } else { 0.0 };
    // Собираем legacy-свойства вместе с выбранной анимацией появления.
    let mut style = ClipStyle {
        // Масштаб объекта.
        scale: file.scale,
        // Смещение по горизонтали.
        pos_x: file.pos_x,
        // Смещение по вертикали.
        pos_y: file.pos_y,
        pivot: MaskVector::new(finite(file.pivot[0]), finite(file.pivot[1])),
        separate_axes: file.separate_axes,
        // Поворот в градусах.
        rotation: file.rotation,
        // Непрозрачность.
        opacity: file.opacity,
        // Сохранение пропорций.
        uniform_scale: file.uniform_scale,
        // Громкость клипа.
        volume: file.volume,
        // Режим наложения.
        blend: file
            .blend_mode
            .as_deref()
            .and_then(BlendMode::from_key)
            .unwrap_or_default(),
        // Стабилизация.
        stabilize: file.stabilize,
        // Подавление шума.
        denoise: file.denoise.min(100),
        detail: file.detail.into(),
        // Автоматическое кадрирование.
        auto_reframe: file.auto_reframe,
        // Новые transform-поля не допускают прямой записи: они валидируют свои инварианты ниже.
        ..ClipStyle::default()
    };
    // Старый файл с одним scale получает одинаковые оси без визуального изменения.
    style.set_scale_axes(file.scale, file.scale_y.unwrap_or(file.scale));
    // Crop сохраняет положительную видимую область даже для повреждённого или старого файла.
    style.set_crop(CropInsets::new(
        file.crop_left,
        file.crop_right,
        file.crop_top,
        file.crop_bottom,
    ));
    // Возвращаем полностью валидированный стиль клипа.
    style
}

// Читаем маркер линейки.
fn marker_of(file: &MarkerFile) -> MarkerRestore {
    // Собираем описание маркера.
    MarkerRestore {
        // Идентификатор маркера заворачивается в тип вида.
        id: MarkerId::from(file.id),
        // Время маркера в тиках.
        at: Time::from_ticks(file.at_ticks),
        // Подпись маркера: отсутствие поля означает «без подписи».
        name: file.name.clone(),
    }
}

// Превращаем отказ разборщика JSON в причину чтения.
pub(super) fn malformed(error: serde_json::Error) -> LoadError {
    // Позицию ошибки разборщик сообщает сам.
    LoadError::Malformed {
        // Номер строки, где разбор остановился.
        line: error.line(),
        // Номер столбца в этой строке.
        column: error.column(),
        // Пояснение разборщика.
        message: error.to_string(),
    }
}

// Обрезаем чужое имя формата для сообщения об отказе.
fn shorten_format(format: &str) -> String {
    // Берём только начало строки: остальное в сообщении не нужно.
    if format.chars().count() <= MAX_REPORTED_FORMAT_LENGTH {
        // Короткое имя показываем целиком.
        return format.to_string();
    }
    // Длинное имя обрезаем и помечаем многоточием.
    let mut shortened: String = format.chars().take(MAX_REPORTED_FORMAT_LENGTH).collect();
    // Добавляем знак того, что строка продолжается.
    shortened.push('…');
    // Возвращаем безопасную для интерфейса строку.
    shortened
}

// Проверяем разбор значений, которые модель не принимает.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;

    // Проверяем, что дробь с нулевым знаменателем отклоняется как недопустимое значение файла.
    #[test]
    // Тест недопустимой дроби.
    fn zero_denominator_ratio_is_rejected() {
        // Дробь с нулевым знаменателем не существует.
        assert_eq!(
            rational_of(RationalFile {
                // Числитель дроби.
                numerator: 1,
                // Нулевой знаменатель.
                denominator: 0,
            }),
            Err(LoadError::Value(ModelError::ZeroDivisor))
        );
    }

    // Проверяем, что чужое имя формата обрезается.
    #[test]
    // Тест обрезки имени формата.
    fn long_format_name_is_shortened() {
        // Длинное имя формата не попадает в сообщение целиком.
        let shortened = shorten_format(&"x".repeat(200));
        // Длина ограничена разумным числом знаков.
        assert_eq!(shortened.chars().count(), MAX_REPORTED_FORMAT_LENGTH + 1);
        // Короткое имя остаётся как есть.
        assert_eq!(shorten_format("fasticreator-project"), FORMAT_NAME);
    }
}
