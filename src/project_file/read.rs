//! Разбор файла проекта в документ.
//! Порядок проверок здесь важен: сначала шапка (имя формата и версия), потом тело файла,
//! потом значения, и только в конце сборка документа с проверкой связей и номеров.
//! Поэтому неподдерживаемая версия сообщается раньше, чем ошибки полей нового формата,
//! а документ приложения остаётся прежним: частично разобранный файл документом не становится.

// Импортируем работу с файлами: чтение байтов и время последней записи.
use super::schema::ClipMotionFile;
use crate::model::project::{ClipFades, ClipMotion};
use std::collections::BTreeMap;
use std::fs;
// Импортируем путь: причины отказа называют файл.
use std::path::Path;
// Импортируем системное время: время сохранения берётся у файла.
use std::time::SystemTime;

// Импортируем вид анимации и свойства клипа.
use crate::model::clip_style::{AnimationPreset, ClipStyle, CropInsets};
use crate::model::creative::{
    EffectInstance, EffectKind, EffectStack, SubtitleOrigin, TextAlignment, TextColor, TextKind,
    TextPresentation, TextStyle, TransitionKind,
};
use crate::model::keyframe::{ClipKeyframes, Keyframe, KeyframeInterpolation, KeyframeTrack};
// Импортируем причину отказа модели.
use crate::model::error::ModelError;
// Импортируем виды идентификаторов: значение из файла заворачивается в тип вида.
use crate::model::effects::{BuiltInEffect, BuiltInTransition, EffectSettings};
use crate::model::ids::{ClipId, EffectId, LinkGroupId, MarkerId, MediaId, TrackId, TransitionId};
// Импортируем маркер и его реестр в документе.
use crate::model::media::MediaSource;
// Импортируем вид содержимого источника.
use crate::model::media::MediaKind;
use crate::model::media::MediaStreams;
// Импортируем типы документа.
use crate::model::project::{ClipContent, Project, Speed, TrackKind};
// Импортируем сборку документа из описания.
use crate::model::project::restore::{
    ClipRestore, MarkerRestore, ProjectRestore, SourceRestore, TrackRestore, TransitionRestore,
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
// Импортируем структуры файла и его константы.
use super::schema::{
    AnimationFile, ClipContentFile, ClipFile, EffectFile, EffectKindFile, FORMAT_NAME,
    FORMAT_VERSION, FileEnvelope, FileHeader, FrameSizeFile, KeyframeInterpolationFile,
    KeyframeTrackFile, KeyframesFile, LEGACY_FORMAT_NAME, MarkerFile, MediaKindFile,
    PreviewQualityFile, ProjectFile, RangeFile, RationalFile, SettingsFile, SourceFile, StyleFile,
    TextAlignmentFile, TextKindFile, TextPresentationFile, TrackFile, TrackKindFile,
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
        // Дорожки документа.
        tracks: file.tracks.iter().map(track_of).collect::<Result<_, _>>()?,
        // Маркеры линейки.
        markers: file.markers.iter().map(marker_of).collect(),
        // Переходы проверяются в `Project::restore` после сборки всех клипов boundary.
        transitions: file
            .transitions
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
        .map_err(LoadError::Value)?;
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
        // Путь к файлу материала, если он записан.
        asset_path: file.path.clone(),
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
        Some(streams) => MediaStreams {
            video: streams.video,
            audio: streams.audio,
        },
        // Файл прежнего вида описывает источник одним видом материала.
        None => MediaStreams::only(media_kind_of(file.kind)),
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
fn track_of(file: &TrackFile) -> Result<TrackRestore, LoadError> {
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
        // Клипы дорожки: каждый читается с проверкой значений.
        clips: file
            .clips
            .iter()
            .map(clip_of)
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
fn clip_of(file: &ClipFile) -> Result<ClipRestore, LoadError> {
    // Диапазон нужен и для проверки clip-local ключей: дальше он переносится без пересчёта.
    let timeline = range_of(file.timeline)?;
    let keyframes = keyframes_of(&file.keyframes)?;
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
        text_presentation: file.text_presentation.map(text_presentation_of),
        // Поток источника: отсутствующее поле оставляет вывод дорожкой при сборке.
        stream: file.stream.map(media_kind_of),
        // Диапазон на таймлайне проверяется конструктором интервала.
        timeline,
        // Точка входа в материал источника.
        source_start: Time::from_ticks(file.source_start_ticks),
        // Скорость читается точной дробью: значение из файла не проходит через число с плавающей точкой.
        speed: Speed::from_ratio(rational_of(file.speed)?)
            // Нулевая скорость отклоняется моделью.
            .map_err(LoadError::Value)?,
        motion: match file.motion {
            ClipMotionFile::Forward => ClipMotion::Forward,
            ClipMotionFile::Reverse => ClipMotion::Reverse,
            ClipMotionFile::Hold => ClipMotion::Hold,
        },
        enabled: !file.disabled,
        fades: ClipFades::new(
            Time::from_ticks(file.fades.in_ticks),
            Time::from_ticks(file.fades.out_ticks),
        ),
        // Свойства клипа из инспектора.
        style: style_of(&file.style),
        // Ключи проверяются отдельно: отрицательное время и дубликаты не становятся документом.
        keyframes,
        // Каждый typed instance несёт свой ID, enabled-state и конкретные параметры provider.
        effects: EffectStack::from_instances(
            file.effects
                .iter()
                .map(effect_of)
                .collect::<Result<_, _>>()?,
        ),
        // Метка связи с другими экземплярами того же материала.
        link: file.link.map(LinkGroupId::from_value),
    })
}

fn text_presentation_of(file: TextPresentationFile) -> TextPresentation {
    let kind = match file.kind {
        TextKindFile::Title => TextKind::Title,
        TextKindFile::Subtitle { origin } => TextKind::Subtitle {
            origin: match origin {
                super::schema::SubtitleOriginFile::Manual => SubtitleOrigin::Manual,
                super::schema::SubtitleOriginFile::Automatic => SubtitleOrigin::Automatic,
            },
        },
    };
    let style = TextStyle::new(
        file.style.font_size_points,
        TextColor::rgba(
            file.style.color.red,
            file.style.color.green,
            file.style.color.blue,
            file.style.color.alpha,
        ),
        match file.style.alignment {
            TextAlignmentFile::Left => TextAlignment::Left,
            TextAlignmentFile::Center => TextAlignment::Center,
            TextAlignmentFile::Right => TextAlignment::Right,
        },
    );
    TextPresentation::new(kind, style)
}

/// Под этим именем хранится эффект нашей более новой версии, которого эта ещё не знает.
const BUILT_IN_PROVIDER: &str = "fasticut";

fn built_in_effect(key: &str, values: &BTreeMap<String, i32>) -> EffectKind {
    BuiltInEffect::from_key(key).map_or_else(
        || EffectKind::Unknown {
            provider_id: BUILT_IN_PROVIDER.to_owned(),
            kind_id: key.to_owned(),
        },
        |effect| EffectKind::BuiltIn(EffectSettings::restored(effect, values)),
    )
}

/// Эффект старого файла, у которого хранилась только сила.
fn with_strength(effect: BuiltInEffect, percent: u8) -> EffectKind {
    EffectKind::BuiltIn(EffectSettings::new(effect).with_value("strength", percent.into()))
}

fn effect_of(file: &EffectFile) -> Result<EffectInstance, LoadError> {
    Ok(EffectInstance::restored(
        EffectId::from_value(file.id),
        match &file.kind {
            EffectKindFile::BuiltIn { effect, values } => built_in_effect(effect, values),
            EffectKindFile::Lut { file } => EffectKind::Lut { file: file.clone() },
            EffectKindFile::TestTint { strength_percent } => {
                with_strength(BuiltInEffect::Tint, *strength_percent)
            }
            EffectKindFile::TestMonochrome => {
                EffectKind::BuiltIn(EffectSettings::new(BuiltInEffect::Monochrome))
            }
            EffectKindFile::TestVignette { strength_percent } => {
                with_strength(BuiltInEffect::Vignette, *strength_percent)
            }
            EffectKindFile::Unknown {
                provider_id,
                kind_id,
            } => EffectKind::Unknown {
                provider_id: provider_id.clone(),
                kind_id: kind_id.clone(),
            },
        },
        file.enabled,
    ))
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
            TransitionKindFile::BuiltIn { transition } => BuiltInTransition::from_key(transition)
                .map_or_else(
                    || TransitionKind::Unknown {
                        provider_id: BUILT_IN_PROVIDER.to_owned(),
                        kind_id: transition.clone(),
                    },
                    TransitionKind::BuiltIn,
                ),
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

// Читаем набор keyframe-дорожек клипа из файла.
fn keyframes_of(file: &KeyframesFile) -> Result<ClipKeyframes, LoadError> {
    Ok(ClipKeyframes::from_tracks(
        keyframe_track_of(&file.position_x)?,
        keyframe_track_of(&file.position_y)?,
        keyframe_track_of(&file.scale)?,
        keyframe_track_of(&file.rotation)?,
        keyframe_track_of(&file.opacity)?,
        keyframe_track_of(&file.volume)?,
    ))
}

// Читаем одну дорожку и передаём модели проверку точного порядка и отсутствия дубликатов.
fn keyframe_track_of(file: &KeyframeTrackFile) -> Result<KeyframeTrack<f32>, LoadError> {
    let interpolation = match file.interpolation {
        KeyframeInterpolationFile::Hold => KeyframeInterpolation::Hold,
        KeyframeInterpolationFile::Linear => KeyframeInterpolation::Linear,
    };
    let keys = file
        .keys
        .iter()
        .map(|key| Keyframe {
            at: Time::from_ticks(key.at_ticks),
            value: key.value,
        })
        .collect();
    let track = KeyframeTrack::from_keys(interpolation, keys).map_err(LoadError::Keyframe)?;
    if !track.values_are_finite() {
        return Err(LoadError::Keyframe(
            crate::model::keyframe::KeyframeError::NotFiniteValue,
        ));
    }
    Ok(track)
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
fn rational_of(file: RationalFile) -> Result<Rational, LoadError> {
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
        blend: file.blend,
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
