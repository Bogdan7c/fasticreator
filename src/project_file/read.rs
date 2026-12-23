//! Разбор файла проекта в документ.
//! Порядок проверок здесь важен: сначала шапка (имя формата и версия), потом тело файла,
//! потом значения, и только в конце сборка документа с проверкой связей и номеров.
//! Поэтому неподдерживаемая версия сообщается раньше, чем ошибки полей нового формата,
//! а документ приложения остаётся прежним: частично разобранный файл документом не становится.

// Импортируем работу с файлами: чтение байтов и время последней записи.
use super::compounds::compound_of;
use super::luts::{LutShelf, lut_of, luts_of};
use super::masks::masks_of;
use super::schema::ClipMotionFile;
use super::speed::speed_curve_of;
use super::text::text_presentation_of;
use crate::model::blend::BlendMode;
use crate::model::project::{ClipFades, ClipMotion};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::{Balance, TrackMix, Volume};
use crate::model::source_color::SourceColor;
use crate::model::speech_fixes::SpeechFix;
use crate::model::text::TextPresentation;
use effect_catalog::{Id, KnobValues, Settings, built_in};
use std::fs;
// Импортируем путь: причины отказа называют файл.
use std::path::Path;
use std::sync::Arc;
// Импортируем системное время: время сохранения берётся у файла.
use std::time::SystemTime;

// Импортируем вид анимации и свойства клипа.
use crate::model::clip_style::{AnimationPreset, ClipStyle, CropInsets};
use crate::model::creative::{
    EffectInstance, EffectKind, EffectStack, TransitionKind, UnknownEffect,
};
// Импортируем причину отказа модели.
use crate::model::error::ModelError;
// Импортируем виды идентификаторов: значение из файла заворачивается в тип вида.
use crate::model::effects::{BuiltInEffect, BuiltInTransition};
use crate::model::ids::{
    ClipId, CompoundId, EffectId, LinkGroupId, MarkerId, MediaId, TrackId, TransitionId,
};
// Импортируем маркер и его реестр в документе.
use crate::model::media::MediaSource;
// Импортируем вид содержимого источника.
use crate::model::media::MediaKind;
use crate::model::media::MediaStreams;
// Импортируем типы документа.
use crate::model::project::{ClipContent, Project, TrackKind};
// Импортируем сборку документа из описания.
use crate::model::project::restore::{
    ClipRestore, MarkerRestore, MontageRestore, ProjectRestore, SourceRestore, TrackRestore,
    TransitionRestore,
};
// Импортируем точную дробь: скорость и частота кадров читаются дробью.
use crate::model::rational::Rational;
// Импортируем настройки проекта.
use crate::model::settings::{
    AudioSettings, FrameRate, FrameSize, PreviewQuality, ProjectSettings,
};
// Импортируем точное время и полуоткрытые интервалы.
use crate::model::time::{Time, TimeRange};

// Импортируем причину отказа чтения.
use super::error::LoadError;
use super::keyframes::{effect_animation_of, legacy_animation_of, style_animation_of};
use super::knobs::{knob_id_of, knob_values_of};
// Импортируем структуры файла и его константы.
use super::schema::{
    AnimationFile, ClipContentFile, ClipFile, EffectFile, EffectKindFile, FORMAT_NAME,
    FORMAT_VERSION, FileEnvelope, FileHeader, FrameSizeFile, LEGACY_FORMAT_NAME, MarkerFile,
    MediaKindFile, MediaStreamsFile, PreviewQualityFile, ProjectFile, RangeFile, RationalFile,
    SettingsFile, SoundRoleFile, SourceFile, SpeechFixFile, StyleFile, TrackFile, TrackKindFile,
    TransitionFile, TransitionKindFile,
};

// Сколько знаков чужого имени формата попадает в сообщение об отказе.
// Ограничение нужно, чтобы чужой файл не напечатал в интерфейсе мегабайтную строку.
const MAX_REPORTED_FORMAT_LENGTH: usize = 32;

// Документ, прочитанный с диска: сам документ и факты окружения, которые в документ не пишутся.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProject {
    // Прочитанный документ: он уже проверен целиком.
    pub document: Project,
    // Время последней успешной записи файла: оно берётся у файла, а не у часов отрисовки.
    pub written_at: Option<SystemTime>,
    // Источники, файлы которых недоступны: из документа они не выбрасываются.
    pub unresolved_sources: Vec<MediaId>,
}

// Читаем проект с диска.
pub fn load_document(path: &Path) -> Result<LoadedProject, LoadError> {
    // Читаем файл целиком: разбор целого текста даёт точные позиции ошибок.
    let bytes = fs::read(path)
        // Причина отказа чтения остаётся типизированной: интерфейс сам подберёт слова.
        .map_err(|error| LoadError::Read {
            // Путь, по которому читали файл.
            path: path.to_path_buf(),
            // Вид отказа ввода-вывода.
            kind: error.kind(),
        })?;
    // Разбираем документ без обращения к диску.
    let document = decode(&bytes)?;
    // Время сохранения берём у самого файла.
    // Если метаданные недоступны, время остаётся неизвестным: выдумывать его нельзя.
    let written_at = fs::metadata(path)
        // Отсутствие метаданных не мешает открыть документ.
        .ok()
        // Из метаданных нужно именно время последнего изменения.
        .and_then(|metadata| metadata.modified().ok());
    // Отмечаем источники, файлы которых недоступны.
    let unresolved_sources = unresolved_sources(&document);
    // Отдаём документ вместе с фактами окружения.
    Ok(LoadedProject {
        // Проверенный документ.
        document,
        // Время записи файла.
        written_at,
        // Источники без доступного файла.
        unresolved_sources,
    })
}

// Разбираем байты файла в документ.
pub fn decode(bytes: &[u8]) -> Result<Project, LoadError> {
    // Читаем шапку: имя формата и версию.
    let header: FileHeader = serde_json::from_slice(bytes)
        // Повреждённый текст сообщается с позицией.
        .map_err(malformed)?;
    // Чужой файл должен быть узнан, а не разобран наугад.
    // Принимаем прежнюю подпись без изменения версии и проверок содержимого документа.
    if header.format != FORMAT_NAME && header.format != LEGACY_FORMAT_NAME {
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
    // Превращаем описание файла в описание документа: здесь проверяются отдельные значения.
    let parts = restore_parts(envelope.project)?;
    // Собираем документ: здесь проверяются связи, диапазоны и занятые номера.
    Project::restore(parts).map_err(LoadError::Restore)
}

// Отмечаем источники, до файлов которых не дотянуться.
// Путь не записан или файла по пути нет: источник остаётся в документе, но помечается неразрешённым.
pub fn unresolved_sources(document: &Project) -> Vec<MediaId> {
    // Обходим источники документа.
    document
        .media_sources()
        .iter()
        .filter(|source| match source.asset_path() {
            // Путь записан: проверяем, существует ли файл.
            Some(path) => !Path::new(path).exists(),
            // Путь не записан: местоположение материала неизвестно.
            None => true,
        })
        // Возвращаем идентификаторы, по которым библиотека сможет показать состояние.
        .map(MediaSource::id)
        .collect()
}

// Превращаем описание файла в описание документа.
fn restore_parts(file: ProjectFile) -> Result<ProjectRestore, LoadError> {
    let luts = luts_of(file.luts)?;
    // Собираем описание целиком: отказ на любом шаге отменяет разбор.
    Ok(ProjectRestore {
        // Настройки проекта читаются с проверкой значений.
        settings: settings_of(file.settings)?,
        // Источники документа.
        sources: file
            .sources
            .iter()
            .map(source_of)
            .collect::<Result<_, _>>()?,
        montage: montage_of(&file.tracks, &file.markers, &file.transitions, &luts)?,
        compounds: file
            .compounds
            .iter()
            .map(|compound| compound_of(compound, &luts))
            .collect::<Result<_, _>>()?,
        speech_fixes: file
            .speech_fixes
            .iter()
            .map(speech_fix_of)
            .collect::<Result<_, _>>()?,
    })
}

fn speech_fix_of(file: &SpeechFixFile) -> Result<(MediaId, SpeechFix), LoadError> {
    let [start, end] = [file.start_ticks, file.end_ticks].map(Time::from_ticks);
    let fix = SpeechFix::new(start, end, &file.text).ok_or(LoadError::BrokenSpeechFix)?;
    Ok((MediaId::from_value(file.source), fix))
}

/// Читает один монтаж. Связи между его объектами проверит `Project::restore`.
pub(super) fn montage_of(
    tracks: &[TrackFile],
    markers: &[MarkerFile],
    transitions: &[TransitionFile],
    luts: &LutShelf,
) -> Result<MontageRestore, LoadError> {
    Ok(MontageRestore {
        tracks: tracks
            .iter()
            .map(|track| track_of(track, luts))
            .collect::<Result<_, _>>()?,
        markers: markers.iter().map(marker_of).collect(),
        transitions: transitions
            .iter()
            .map(transition_of)
            .collect::<Result<_, _>>()?,
    })
}

// Читаем настройки проекта.
fn settings_of(file: SettingsFile) -> Result<ProjectSettings, LoadError> {
    // Размер кадра проверяется своим конструктором.
    let frame_size = FrameSize::new(file.frame_size.width, file.frame_size.height)
        // Отказ модели переносится в причину чтения.
        .map_err(LoadError::Value)?;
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
        .with_preview_quality(preview_quality_of(file.preview_quality)))
}

// Переводим качество preview файла в режим модели.
fn preview_quality_of(quality: PreviewQualityFile) -> PreviewQuality {
    // Выбираем точный вариант перечисления.
    match quality {
        // Черновое качество.
        PreviewQualityFile::Draft => PreviewQuality::Draft,
        // Полное качество.
        PreviewQualityFile::Full => PreviewQuality::Full,
    }
}

// Читаем медиаисточник.
fn source_of(file: &SourceFile) -> Result<SourceRestore, LoadError> {
    // Собираем описание источника: значения проверит сборка документа.
    Ok(SourceRestore {
        // Идентификатор источника заворачивается в тип вида.
        id: MediaId::from_value(file.id),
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
        // Путь к файлу материала, если он записан.
        asset_path: file.path.clone(),
    })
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
fn track_of(file: &TrackFile, luts: &LutShelf) -> Result<TrackRestore, LoadError> {
    // Собираем описание дорожки вместе с клипами.
    Ok(TrackRestore {
        // Идентификатор дорожки заворачивается в тип вида.
        id: TrackId::from_value(file.id),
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
        effects: effects_of(&file.effects, luts)?,
        // Клипы дорожки: каждый читается с проверкой значений.
        clips: file
            .clips
            .iter()
            .map(|clip| clip_of(clip, luts))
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
fn clip_of(file: &ClipFile, luts: &LutShelf) -> Result<ClipRestore, LoadError> {
    // Диапазон нужен и для проверки clip-local ключей: дальше он переносится без пересчёта.
    let timeline = range_of(file.timeline)?;
    let style = style_of(&file.style);
    let keyframes = if file.animation.is_empty() {
        legacy_animation_of(&file.keyframes, &style)?
    } else {
        style_animation_of(&file.animation)?
    };
    keyframes
        .validate_duration(timeline.duration())
        .map_err(LoadError::Keyframe)?;
    // Собираем описание клипа.
    Ok(ClipRestore {
        // Идентификатор клипа заворачивается в тип вида.
        id: ClipId::from_value(file.id),
        // Подпись клипа.
        name: file.name.clone(),
        // Содержимое: ссылка на источник или собственный текст проекта.
        content: content_of(&file.content),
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
        // Свойства клипа из инспектора.
        style,
        // Ключи проверяются отдельно: отрицательное время и дубликаты не становятся документом.
        keyframes,
        // Каждый typed instance несёт свой ID, enabled-state и конкретные параметры provider.
        effects: effects_of(&file.effects, luts)?,
        // Метка связи с другими экземплярами того же материала.
        masks: masks_of(&file.masks)?,
        link: file.link.map(LinkGroupId::from_value),
    })
}

fn effects_of(files: &[EffectFile], luts: &LutShelf) -> Result<EffectStack, LoadError> {
    let instances = files
        .iter()
        .map(|file| effect_of(file, luts))
        .collect::<Result<_, _>>()?;
    Ok(EffectStack::from_instances(instances))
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

/// Под этим именем хранится эффект нашей более новой версии, которого эта ещё не знает.
const BUILT_IN_PROVIDER: &str = "fasticut";

fn catalog_effect(key: &str, values: KnobValues) -> EffectKind {
    match Id::new(key).and_then(built_in::effect) {
        Some(effect) => EffectKind::Catalog(Settings::restored(Arc::clone(effect), values)),
        None => EffectKind::Unknown(UnknownEffect {
            provider_id: BUILT_IN_PROVIDER.to_owned(),
            kind_id: key.to_owned(),
            values,
        }),
    }
}

/// Эффект старого файла, у которого хранилась только сила.
fn with_strength(effect: BuiltInEffect, percent: u8) -> Result<EffectKind, LoadError> {
    let strength = (knob_id_of("strength")?, f32::from(percent).into());
    Ok(catalog_effect(effect.key(), KnobValues::from([strength])))
}

fn effect_of(file: &EffectFile, luts: &LutShelf) -> Result<EffectInstance, LoadError> {
    let kind = match &file.kind {
        EffectKindFile::BuiltIn { effect, values } => {
            catalog_effect(effect, knob_values_of(values)?)
        }
        EffectKindFile::Lut {
            table,
            input,
            values,
        } => EffectKind::Lut(lut_of(luts, table, input, values)?),
        EffectKindFile::TestTint { strength_percent } => {
            with_strength(BuiltInEffect::Tint, *strength_percent)?
        }
        EffectKindFile::TestMonochrome => EffectKind::from(BuiltInEffect::Monochrome),
        EffectKindFile::TestVignette { strength_percent } => {
            with_strength(BuiltInEffect::Vignette, *strength_percent)?
        }
        // Прежние версии помечали так и эффекты нашей же более новой сборки.
        EffectKindFile::Unknown {
            provider_id,
            kind_id,
            values,
        } if provider_id == BUILT_IN_PROVIDER => catalog_effect(kind_id, knob_values_of(values)?),
        EffectKindFile::Unknown {
            provider_id,
            kind_id,
            values,
        } => EffectKind::Unknown(UnknownEffect {
            provider_id: provider_id.clone(),
            kind_id: kind_id.clone(),
            values: knob_values_of(values)?,
        }),
    };
    let keyframes = effect_animation_of(&file.animation)?;
    Ok(EffectInstance::restored(
        EffectId::from_value(file.id),
        kind,
        file.enabled,
        keyframes,
        masks_of(&file.masks)?,
    ))
}

fn catalog_transition(key: &str) -> TransitionKind {
    BuiltInTransition::from_key(key).map_or_else(
        || TransitionKind::Unknown {
            provider_id: BUILT_IN_PROVIDER.to_owned(),
            kind_id: key.to_owned(),
        },
        TransitionKind::BuiltIn,
    )
}

fn transition_of(file: &TransitionFile) -> Result<TransitionRestore, LoadError> {
    Ok(TransitionRestore {
        id: TransitionId::from_value(file.id),
        outgoing: ClipId::from_value(file.outgoing),
        incoming: ClipId::from_value(file.incoming),
        duration: Time::from_ticks(file.duration_ticks),
        kind: match &file.kind {
            TransitionKindFile::TestCrossfade => {
                TransitionKind::BuiltIn(BuiltInTransition::CrossDissolve)
            }
            TransitionKindFile::BuiltIn { transition } => catalog_transition(transition),
            TransitionKindFile::Unknown {
                provider_id,
                kind_id,
            } if provider_id == BUILT_IN_PROVIDER => catalog_transition(kind_id),
            TransitionKindFile::Unknown {
                provider_id,
                kind_id,
            } => TransitionKind::Unknown {
                provider_id: provider_id.clone(),
                kind_id: kind_id.clone(),
            },
        },
    })
}

// Читаем содержимое клипа.
fn content_of(content: &ClipContentFile) -> ClipContent {
    // Сопоставляем вариант файла содержимому клипа.
    match content {
        // Медиаклип ссылается на источник по идентификатору.
        ClipContentFile::Media { source } => ClipContent::Media(MediaId::from_value(*source)),
        // Текстовый клип хранит собственный текст проекта.
        ClipContentFile::Text { text } => ClipContent::Text {
            // Текст клипа.
            text: text.clone(),
        },
        ClipContentFile::Adjustment => ClipContent::Adjustment,
        ClipContentFile::Compound { compound } => {
            ClipContent::Compound(CompoundId::from_value(*compound))
        }
    }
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
fn style_of(file: &StyleFile) -> ClipStyle {
    // Собираем legacy-свойства вместе с выбранной анимацией появления.
    let mut style = ClipStyle {
        // Масштаб объекта.
        scale: file.scale,
        // Смещение по горизонтали.
        pos_x: file.pos_x,
        // Смещение по вертикали.
        pos_y: file.pos_y,
        // Поворот в градусах.
        rotation: file.rotation,
        // Непрозрачность.
        opacity: file.opacity,
        // Сохранение пропорций.
        uniform_scale: file.uniform_scale,
        // Громкость клипа.
        volume: file.volume,
        // Экспозиция.
        exposure: file.exposure,
        // Насыщенность.
        saturation: file.saturation,
        // Режим наложения.
        blend: file
            .blend_mode
            .as_deref()
            .and_then(BlendMode::from_key)
            .unwrap_or_default(),
        // Стабилизация.
        stabilize: file.stabilize,
        // Подавление шума.
        denoise: file.denoise,
        // Автоматическое кадрирование.
        auto_reframe: file.auto_reframe,
        // Выбранная анимация появления.
        animation: file.animation.map(animation_of),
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

// Читаем вид анимации появления.
fn animation_of(animation: AnimationFile) -> AnimationPreset {
    // Сопоставляем слово в файле виду анимации.
    match animation {
        // Проявление.
        AnimationFile::Fade => AnimationPreset::Fade,
        // Выезд.
        AnimationFile::Slide => AnimationPreset::Slide,
        // Наплыв.
        AnimationFile::Zoom => AnimationPreset::Zoom,
    }
}

// Читаем маркер линейки.
fn marker_of(file: &MarkerFile) -> MarkerRestore {
    // Собираем описание маркера.
    MarkerRestore {
        // Идентификатор маркера заворачивается в тип вида.
        id: MarkerId::from_value(file.id),
        // Время маркера в тиках.
        at: Time::from_ticks(file.at_ticks),
        // Подпись маркера: отсутствие поля означает «без подписи».
        name: file.name.clone(),
    }
}

// Превращаем отказ разборщика JSON в причину чтения.
fn malformed(error: serde_json::Error) -> LoadError {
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
        assert_eq!(shorten_format("fasticut-project"), FORMAT_NAME);
    }
}
