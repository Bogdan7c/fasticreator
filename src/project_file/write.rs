//! Превращение документа в байты файла проекта.
//! Здесь нет обращения к диску: кодирование — чистое преобразование, поэтому ошибка
//! сериализации не может испортить уже записанный файл.

// Импортируем вид анимации и свойства клипа: их записывает инспектор.
use super::schema::{
    ClipMotionFile, FORMAT_VERSION_WITHOUT_SOUND_CARE, FORMAT_VERSION_WITHOUT_SPEED_POINTS,
    FORMAT_VERSION_WITHOUT_TEXT_DESIGN, FadesFile, SoundRoleFile,
};
use super::speed::speed_points_file;
use super::text::{is_simple, is_spoken, text_presentation_file};
use crate::model::blend::BlendMode;
use crate::model::clip_style::{AnimationPreset, ClipStyle};
use crate::model::creative::{EffectInstance, EffectKind, EffectStack, Transition, TransitionKind};
use crate::model::project::ClipMotion;
use crate::model::sound_care::{RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::{TrackMix, Volume};
use crate::model::source_color::SourceColor;
use crate::model::speed_curve::SpeedRendering;
// Импортируем типы дорожек: вид дорожки записывается словом.
use crate::model::media::MediaKind;
// Импортируем типы документа, которые описывает файл.
use crate::model::project::{Clip, ClipContent, Project, SequenceId, Track, TrackKind};
// Импортируем настройки проекта: размер кадра, частота и звук.
use crate::model::settings::{FrameRate, PreviewQuality, ProjectSettings};
// Импортируем полуоткрытые интервалы: в файл они попадают началом и концом в тиках.
use crate::model::time::TimeRange;

// Импортируем причину отказа записи.
use super::compounds::{MontageFile, compound_files, montage_file};
use super::error::WriteError;
use super::keyframes::{LegacyKeyframesFile, effect_animation_file, style_animation_file};
use super::knobs::{knob_value_file, knob_values_file};
use super::luts::{input_file, lut_files, lut_id};
use super::masks::masks_file;
// Импортируем структуры файла и его константы.
use super::schema::{
    AnimationFile, AudioFile, ClipContentFile, ClipFile, EffectFile, EffectKindFile, FORMAT_NAME,
    FORMAT_VERSION, FORMAT_VERSION_WITHOUT_ANIMATION, FORMAT_VERSION_WITHOUT_CLEAN_VOICE,
    FORMAT_VERSION_WITHOUT_COLOR_PROFILES, FORMAT_VERSION_WITHOUT_COMPOUNDS,
    FORMAT_VERSION_WITHOUT_LAYERS, FORMAT_VERSION_WITHOUT_LUTS, FORMAT_VERSION_WITHOUT_MASKS,
    FORMAT_VERSION_WITHOUT_MIX, FORMAT_VERSION_WITHOUT_SPEECH_FIXES,
    FORMAT_VERSION_WITHOUT_SPOKEN_WORDS, FORMAT_VERSION_WITHOUT_TYPED_KNOBS, FileEnvelope,
    FrameRateFile, FrameSizeFile, MarkerFile, MediaKindFile, MediaStreamsFile, PreviewQualityFile,
    ProjectFile, RangeFile, RationalFile, SettingsFile, SourceFile, SpeechFixFile, StyleFile,
    TrackFile, TrackKindFile, TransitionFile, TransitionKindFile,
};
// Превращаем документ в текст файла проекта.
pub fn encode(project: &Project) -> Result<Vec<u8>, WriteError> {
    // Собираем конверт: шапка с версией плюс описание документа.
    let envelope = FileEnvelope {
        // Имя формата отличает наш файл от чужого.
        format: FORMAT_NAME.to_string(),
        // Версия формата растёт при изменении смысла полей.
        version: format_version(project),
        // Описание документа.
        project: project_file(project),
    };
    // Печатаем читаемый JSON: файл проекта должен открываться глазами и сравниваться построчно.
    serde_json::to_vec_pretty(&envelope)
        // Нечисловое значение в свойствах клипа — единственная причина отказа здесь.
        .map_err(|error| WriteError::NotSerializable {
            // Пояснение разборщика JSON.
            message: error.to_string(),
        })
}

/// Есть ли у эффектов ручки, которых не прочтут версии с одними целыми числами.
fn types_knobs(effects: &EffectStack) -> bool {
    let is_whole = |value| knob_value_file(value).is_whole();
    let is_number = |value| knob_value_file(value).is_number();
    effects.instances().iter().any(|effect| {
        let settings = effect.kind().settings();
        // Прежние версии прочтут неизвестный эффект, но выбросят его ручки.
        let is_unknown = settings.is_none();
        let mut values = settings.into_iter().flat_map(|item| item.values().values());
        let mut tracks = effect.keyframes().iter();
        is_unknown
            || !values.all(is_whole)
            || !tracks.all(|(_, track)| track.keys().iter().all(|key| is_number(&key.value)))
    })
}

/// Наименьшая версия, в которую помещается документ.
fn format_version(project: &Project) -> u32 {
    let has = |property: fn(&Clip) -> bool| project.clips_everywhere().any(property);
    let has_masks_or_blending =
        |clip: &Clip| clip.style().blend != BlendMode::Normal || clip.all_masks().next().is_some();
    let has_speed_points = |clip: &Clip| {
        clip.speed().constant().is_none() || clip.speed_rendering() != SpeedRendering::default()
    };
    let has_clean_voice = |clip: &Clip| clip.voice_care().is_cleaned();
    let has_voice_care = |clip: &Clip| clip.voice_care() != VoiceCare::default();
    let has_text_design = |clip: &Clip| {
        let mut text = clip.text_presentation().into_iter();
        text.any(|text| !is_simple(text))
    };
    let has_spoken_words = |clip: &Clip| clip.text_presentation().is_some_and(is_spoken);
    let has_ceiling = project.settings().audio().ceiling() != Volume::UNITY;
    let has_automation = has_track(project, |track| !is_mixed_by_hand(track));
    let has_lut = |clip: &Clip| {
        let mut effects = clip.effects().instances().iter();
        effects.any(|effect| matches!(effect.kind(), EffectKind::Lut(_)))
    };
    let has_typed_knobs = |clip: &Clip| types_knobs(clip.effects());
    let mut sources = project.media_sources().iter();
    if has(has_typed_knobs) || has_track(project, |track| types_knobs(track.effects())) {
        FORMAT_VERSION
    } else if has(has_lut) {
        FORMAT_VERSION_WITHOUT_TYPED_KNOBS
    } else if sources.any(|source| source.color() != SourceColor::AsRecorded) {
        FORMAT_VERSION_WITHOUT_LUTS
    } else if !project.speech_fixes().is_empty() {
        FORMAT_VERSION_WITHOUT_COLOR_PROFILES
    } else if has(has_spoken_words) {
        FORMAT_VERSION_WITHOUT_SPEECH_FIXES
    } else if has(has_clean_voice) {
        FORMAT_VERSION_WITHOUT_SPOKEN_WORDS
    } else if has_ceiling || has(has_voice_care) || has_automation {
        FORMAT_VERSION_WITHOUT_CLEAN_VOICE
    } else if is_mixed(project) {
        FORMAT_VERSION_WITHOUT_SOUND_CARE
    } else if has(has_text_design) {
        FORMAT_VERSION_WITHOUT_MIX
    } else if has(has_speed_points) {
        FORMAT_VERSION_WITHOUT_TEXT_DESIGN
    } else if !project.compounds().is_empty() {
        FORMAT_VERSION_WITHOUT_SPEED_POINTS
    } else if has(has_masks_or_blending) {
        FORMAT_VERSION_WITHOUT_COMPOUNDS
    } else if has(Clip::is_animated) {
        FORMAT_VERSION_WITHOUT_MASKS
    } else if has(Clip::is_adjustment) {
        FORMAT_VERSION_WITHOUT_ANIMATION
    } else {
        FORMAT_VERSION_WITHOUT_LAYERS
    }
}

/// Трогали ли громкость дорожек или общего выхода: прежний редактор потерял бы её молча.
fn is_mixed(project: &Project) -> bool {
    project.settings().audio().master() != Volume::UNITY
        || has_track(project, |track| track.mix() != TrackMix::default())
}

/// Хватает ли дорожке громкости, баланса и соло: ни автоматики, ни своих эффектов у неё нет.
fn is_mixed_by_hand(track: &Track) -> bool {
    let mix = track.mix();
    track.effects().instances().is_empty()
        && mix.role == RoleChoice::Guessed
        && !mix.ducking.is_on()
}

/// Есть ли в проекте, считая составные клипы, дорожка с таким сведением.
fn has_track(project: &Project, property: impl Fn(&Track) -> bool) -> bool {
    let compounds = project.compounds().iter();
    let sequences = compounds.map(|compound| SequenceId::Compound(compound.id()));
    let mut montages = std::iter::once(SequenceId::Root)
        .chain(sequences)
        .filter_map(|sequence| project.montage(sequence));
    montages.any(|montage| {
        let mut tracks = montage.tracks().iter();
        tracks.any(&property)
    })
}

// Описываем документ целиком.
fn project_file(project: &Project) -> ProjectFile {
    // Файл всегда описывает главный монтаж, даже если сейчас открыт составной клип.
    let MontageFile {
        tracks,
        markers,
        transitions,
    } = project
        .montage(SequenceId::Root)
        .map(montage_file)
        .unwrap_or_default();
    ProjectFile {
        settings: settings_file(project.settings()),
        sources: project.media_sources().iter().map(source_file).collect(),
        tracks,
        markers,
        transitions,
        compounds: compound_files(project),
        luts: lut_files(project),
        speech_fixes: project
            .speech_fixes()
            .iter()
            .map(|(source, fix)| SpeechFixFile {
                source: source.value(),
                start_ticks: fix.start().ticks(),
                end_ticks: fix.end().ticks(),
                text: fix.text().to_owned(),
            })
            .collect(),
    }
}

// Описываем настройки проекта.
fn settings_file(settings: ProjectSettings) -> SettingsFile {
    // Параметры звука проекта.
    let audio = settings.audio();
    // Собираем четыре раздела настроек.
    SettingsFile {
        // Размер кадра проекта.
        frame_size: FrameSizeFile {
            // Ширина кадра в пикселях.
            width: settings.frame_size().width(),
            // Высота кадра в пикселях.
            height: settings.frame_size().height(),
        },
        // Частота кадров проекта.
        frame_rate: frame_rate_file(settings.frame_rate()),
        // Параметры звука проекта.
        audio: AudioFile {
            // Частота дискретизации в герцах.
            sample_rate_hz: audio.sample_rate_hz(),
            // Число каналов звука.
            channels: audio.channels(),
            master_db: audio.master().db(),
            ceiling_db: audio.ceiling().db(),
        },
        // Качество preview — настоящее свойство проекта, а не состояние панели.
        preview_quality: preview_quality_file(settings.preview_quality()),
    }
}

// Переводим качество preview модели в читаемое значение файла.
fn preview_quality_file(quality: PreviewQuality) -> PreviewQualityFile {
    // Выбираем вариант по точному режиму.
    match quality {
        // Черновой режим.
        PreviewQuality::Draft => PreviewQualityFile::Draft,
        // Полный режим.
        PreviewQuality::Full => PreviewQualityFile::Full,
    }
}

// Описываем медиаисточник.
fn source_file(source: &crate::model::media::MediaSource) -> SourceFile {
    // Собираем описание источника.
    SourceFile {
        // Устойчивый идентификатор источника.
        id: source.id().value(),
        // Имя источника для библиотеки.
        name: source.name().to_string(),
        // Вид содержимого записывается словом.
        kind: media_kind_file(source.kind()),
        // Потоки материала: у них есть своё место в файле.
        streams: Some(MediaStreamsFile {
            // Видеопоток.
            video: source.streams().video,
            // Звуковой поток.
            audio: source.streams().audio,
        }),
        // Длительность материала в тиках: точное значение без округления.
        duration_ticks: source.duration().ticks(),
        // Геометрия source сохраняется отдельно от frame size холста проекта.
        frame_size: source.frame_size().map(|frame_size| FrameSizeFile {
            // Ширина подтверждённого видеокадра.
            width: frame_size.width(),
            // Высота подтверждённого видеокадра.
            height: frame_size.height(),
        }),
        frame_rate: source.frame_rate().map(frame_rate_file),
        still: source.is_still(),
        color_profile: source
            .color()
            .profile()
            .map(|profile| profile.key().to_owned()),
        // Путь к файлу материала, если он записан в документе.
        path: source.asset_path().map(str::to_string),
    }
}

/// Частота хранится дробью: 29.97 не превращается в приближение.
fn frame_rate_file(frame_rate: FrameRate) -> FrameRateFile {
    let ratio = frame_rate.ratio();
    FrameRateFile {
        numerator: u32::try_from(ratio.numerator()).unwrap_or(u32::MAX),
        denominator: u32::try_from(ratio.denominator()).unwrap_or(u32::MAX),
    }
}

// Описываем вид содержимого источника.
fn media_kind_file(kind: MediaKind) -> MediaKindFile {
    // Сопоставляем вид содержимого слову в файле.
    match kind {
        // Видеоматериал.
        MediaKind::Video => MediaKindFile::Video,
        // Звуковой материал.
        MediaKind::Audio => MediaKindFile::Audio,
    }
}

// Описываем дорожку вместе с её клипами.
pub(super) fn track_file(track: &Track) -> TrackFile {
    // Собираем описание дорожки.
    TrackFile {
        // Устойчивый идентификатор дорожки.
        id: track.id().value(),
        // Вид дорожки записывается словом.
        kind: track_kind_file(track.kind()),
        // Подпись дорожки.
        name: track.name().to_string(),
        // Видимость дорожки на холсте.
        visible: track.visible(),
        // Запрет правок клипов дорожки.
        locked: track.locked(),
        // Приглушение звука дорожки.
        muted: track.muted(),
        solo: track.mix().solo,
        volume_db: track.mix().volume.db(),
        balance: track.mix().balance.percent().into(),
        role: match track.mix().role {
            RoleChoice::Guessed => None,
            RoleChoice::Chosen(SoundRole::Voice) => Some(SoundRoleFile::Voice),
            RoleChoice::Chosen(SoundRole::Music) => Some(SoundRoleFile::Music),
            RoleChoice::Chosen(SoundRole::Effects) => Some(SoundRoleFile::Effects),
        },
        ducking_db: track.mix().ducking.db(),
        effects: track
            .effects()
            .instances()
            .iter()
            .map(effect_file)
            .collect(),
        // Клипы в порядке времени.
        clips: track.clips().iter().map(clip_file).collect(),
    }
}

// Описываем вид дорожки.
fn track_kind_file(kind: TrackKind) -> TrackKindFile {
    // Сопоставляем вид дорожки слову в файле.
    match kind {
        // Основная видеодорожка.
        TrackKind::Video => TrackKindFile::Video,
        // Дорожка подписей.
        TrackKind::Text => TrackKindFile::Text,
        // Звуковая дорожка.
        TrackKind::Audio => TrackKindFile::Audio,
    }
}

// Описываем клип.
fn clip_file(clip: &Clip) -> ClipFile {
    // Собираем описание клипа.
    ClipFile {
        // Устойчивый идентификатор клипа.
        id: clip.id().value(),
        // Подпись клипа.
        name: clip.name().to_string(),
        // Содержимое: ссылка на источник или собственный текст проекта.
        content: clip_content_file(clip.content()),
        // Text presentation не пишется у media-клипа: файл не заявляет фиктивный стиль.
        text_presentation: clip.text_presentation().map(text_presentation_file),
        // Поток источника: его записывают только медиаклипы.
        //
        // У текстового клипа потока нет, и файл не должен утверждать фиктивный видеопоток;
        // чтение поставит нейтральное значение само.
        stream: match clip.content() {
            // Медиаклип записывает выбранный поток.
            ClipContent::Media(_) | ClipContent::Adjustment | ClipContent::Compound(_) => {
                Some(media_kind_file(clip.stream()))
            }
            // Текстовый клип поток не записывает.
            ClipContent::Text { .. } => None,
        },
        // Диапазон клипа на таймлайне.
        timeline: range_file(clip.timeline()),
        // Точка входа в материал источника.
        source_start_ticks: clip.source_start().ticks(),
        speed: rational_file(clip.speed().first().ratio()),
        speed_points: speed_points_file(clip.speed()),
        speed_rendering: clip.speed_rendering().into(),
        motion: match clip.motion() {
            ClipMotion::Forward => ClipMotionFile::Forward,
            ClipMotion::Reverse => ClipMotionFile::Reverse,
            ClipMotion::Hold => ClipMotionFile::Hold,
        },
        disabled: !clip.enabled(),
        voice_evenness: clip.voice_care().evenness(),
        voice_cleaning: clip.voice_care().cleaning(),
        fades: FadesFile {
            in_ticks: clip.fades().fade_in().ticks(),
            out_ticks: clip.fades().fade_out().ticks(),
        },
        // Свойства клипа из инспектора.
        style: style_file(clip.style()),
        // Дорожки пишутся отдельно от постоянного style и сохраняют точные тики.
        animation: style_animation_file(clip.keyframes()),
        keyframes: LegacyKeyframesFile::default(),
        // Effects/filters сохраняют порядок, ID и enabled-state.
        effects: clip.effects().instances().iter().map(effect_file).collect(),
        masks: masks_file(clip.masks()),
        // Метка связи с другими экземплярами того же материала.
        link: clip.link().map(|group| group.value()),
    }
}

fn effect_file(instance: &EffectInstance) -> EffectFile {
    EffectFile {
        id: instance.id().value(),
        kind: match instance.kind() {
            EffectKind::Catalog(settings) => EffectKindFile::BuiltIn {
                effect: settings.effect().id().as_str().to_owned(),
                values: knob_values_file(settings.values()),
            },
            EffectKind::Lut(settings) => EffectKindFile::Lut {
                table: lut_id(settings.table()),
                input: input_file(settings.input()),
                values: knob_values_file(settings.settings().values()),
            },
            EffectKind::Unknown(effect) => EffectKindFile::Unknown {
                provider_id: effect.provider_id.clone(),
                kind_id: effect.kind_id.clone(),
                values: knob_values_file(&effect.values),
            },
        },
        enabled: instance.enabled(),
        animation: effect_animation_file(instance.keyframes()),
        masks: masks_file(instance.masks()),
    }
}

pub(super) fn transition_file(transition: &Transition) -> TransitionFile {
    TransitionFile {
        id: transition.id().value(),
        outgoing: transition.outgoing().value(),
        incoming: transition.incoming().value(),
        duration_ticks: transition.duration().ticks(),
        kind: match transition.kind() {
            TransitionKind::BuiltIn(transition) => TransitionKindFile::BuiltIn {
                transition: transition.key().to_owned(),
            },
            TransitionKind::Unknown {
                provider_id,
                kind_id,
            } => TransitionKindFile::Unknown {
                provider_id: provider_id.clone(),
                kind_id: kind_id.clone(),
            },
        },
    }
}

// Описываем содержимое клипа.
fn clip_content_file(content: &ClipContent) -> ClipContentFile {
    // Сопоставляем содержимое варианту файла.
    match content {
        // Медиаклип ссылается на источник по идентификатору.
        ClipContent::Media(source) => ClipContentFile::Media {
            // Идентификатор источника.
            source: source.value(),
        },
        // Текстовый клип хранит собственный текст проекта.
        ClipContent::Text { text } => ClipContentFile::Text {
            // Текст клипа.
            text: text.clone(),
        },
        ClipContent::Adjustment => ClipContentFile::Adjustment,
        ClipContent::Compound(compound) => ClipContentFile::Compound {
            compound: compound.value(),
        },
    }
}

// Описываем свойства клипа из инспектора.
fn style_file(style: &ClipStyle) -> StyleFile {
    // Собираем описание всех свойств.
    StyleFile {
        // Масштаб объекта.
        scale: style.scale,
        // Независимая Y-ось сохраняется даже при uniform mode, чтобы переключение было обратимым.
        scale_y: Some(style.scale_y()),
        // Смещение по горизонтали.
        pos_x: style.pos_x,
        // Смещение по вертикали.
        pos_y: style.pos_y,
        // Поворот в градусах.
        rotation: style.rotation,
        // Непрозрачность.
        opacity: style.opacity,
        // Сохранение пропорций.
        uniform_scale: style.uniform_scale,
        // Crop хранится нормированным, поэтому не зависит от разрешения source-файла.
        crop_left: style.crop().left(),
        // Crop хранится нормированным, поэтому не зависит от разрешения source-файла.
        crop_right: style.crop().right(),
        // Crop хранится нормированным, поэтому не зависит от разрешения source-файла.
        crop_top: style.crop().top(),
        // Crop хранится нормированным, поэтому не зависит от разрешения source-файла.
        crop_bottom: style.crop().bottom(),
        // Громкость клипа.
        volume: style.volume,
        // Экспозиция.
        exposure: style.exposure,
        // Насыщенность.
        saturation: style.saturation,
        // Режим наложения.
        // Прежние версии требуют это поле, хотя ничего с ним не делали.
        blend: true,
        blend_mode: (style.blend != BlendMode::Normal).then(|| style.blend.key().to_owned()),
        // Стабилизация.
        stabilize: style.stabilize,
        // Подавление шума.
        denoise: style.denoise,
        // Автоматическое кадрирование.
        auto_reframe: style.auto_reframe,
        // Выбранная анимация появления.
        animation: style.animation.map(animation_file),
    }
}

// Описываем вид анимации появления.
fn animation_file(animation: AnimationPreset) -> AnimationFile {
    // Сопоставляем вид анимации слову в файле.
    match animation {
        // Проявление.
        AnimationPreset::Fade => AnimationFile::Fade,
        // Выезд.
        AnimationPreset::Slide => AnimationFile::Slide,
        // Наплыв.
        AnimationPreset::Zoom => AnimationFile::Zoom,
    }
}

// Описываем маркер линейки.
pub(super) fn marker_file(marker: &crate::model::marker::Marker) -> MarkerFile {
    // Собираем описание маркера.
    MarkerFile {
        // Устойчивый идентификатор маркера.
        id: marker.id().value(),
        // Время маркера в тиках.
        at_ticks: marker.at().ticks(),
        // Подпись маркера: маркер без подписи в файл не пишется.
        name: marker.name().map(str::to_string),
    }
}

// Описываем полуоткрытый интервал времени.
fn range_file(range: TimeRange) -> RangeFile {
    // Собираем начало и конец интервала.
    RangeFile {
        // Начало интервала.
        start_ticks: range.start().ticks(),
        // Конец интервала: сам конец в интервал не входит.
        end_ticks: range.end().ticks(),
    }
}

// Описываем точную дробь.
pub(super) fn rational_file(value: crate::model::rational::Rational) -> RationalFile {
    // Собираем числитель и знаменатель.
    RationalFile {
        // Числитель дроби.
        numerator: value.numerator(),
        // Знаменатель дроби.
        denominator: value.denominator(),
    }
}

// Проверяем, что время записывается именно тиками: это контракт точности файла.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем сборку документа из описания: она нужна для проверки свойств клипа.
    use crate::model::project::restore::{
        ClipRestore, MontageRestore, ProjectRestore, SourceRestore, TrackRestore,
    };
    // Импортируем вид материала и потоки: описание источника принимает их.
    use crate::model::media::{MediaKind, MediaStreams};
    // Импортируем идентификаторы документа.
    use crate::model::ids::{ClipId, MediaId, TrackId};
    // Импортируем скорость клипа.
    use crate::model::project::Speed;
    // Импортируем точку входа времени.
    use crate::model::time::Time;

    // Проверяем, что время и скорость попадают в файл без потери точности.
    #[test]
    // Тест точных значений.
    fn exact_time_and_speed_reach_the_file() {
        // Собираем документ с клипом, который начинается на дробной секунде.
        let project = Project::restore(ProjectRestore {
            // Настройки по умолчанию.
            settings: ProjectSettings::default(),
            // Один источник.
            sources: vec![SourceRestore {
                // Идентификатор источника.
                id: MediaId::from_value(1),
                // Имя источника.
                name: "clip.mp4".to_string(),
                // Видеоматериал.
                kind: MediaKind::Video,
                // Видеофайл несёт один поток.
                streams: Some(MediaStreams::only(MediaKind::Video)),
                // Длительность материала.
                duration: Time::try_from_secs_f64(20.0).unwrap(),
                // Тестовый source не задаёт отдельную geometry видеопотока.
                frame_size: None,
                frame_rate: None,
                color: Default::default(),
                still: false,
                // Путь к файлу материала.
                asset_path: Some("/media/clip.mp4".to_string()),
            }],
            montage: MontageRestore {
                tracks: vec![TrackRestore {
                    // Идентификатор дорожки.
                    id: TrackId::from_value(2),
                    // Видеодорожка.
                    kind: TrackKind::Video,
                    // Подпись дорожки.
                    name: "V1".to_string(),
                    // Дорожка видима.
                    visible: true,
                    // Правки разрешены.
                    locked: false,
                    // Звук включён.
                    muted: false,
                    mix: Default::default(),
                    effects: Default::default(),
                    // Клип со скоростью 1.25 и дробным началом.
                    clips: vec![ClipRestore {
                        // Идентификатор клипа.
                        id: ClipId::from_value(3),
                        // Подпись клипа.
                        name: "clip".to_string(),
                        // Ссылка на источник.
                        content: ClipContent::Media(MediaId::from_value(1)),
                        // Медиаклип не имеет text presentation.
                        text_presentation: None,
                        // Клип берёт видеопоток источника.
                        stream: Some(MediaKind::Video),
                        // Диапазон начинается на секунде 1001/30000.
                        timeline: TimeRange::new(
                            Time::try_from_secs_f64(1001.0 / 30000.0).unwrap(),
                            Time::try_from_secs_f64(3.0).unwrap(),
                        )
                        .unwrap(),
                        // Материал начинается не с начала.
                        source_start: Time::try_from_secs_f64(0.5).unwrap(),
                        // Скорость 1.25 записана тысячными долями.
                        speed: Speed::from_multiplier(1.25).unwrap().into(),
                        speed_rendering: Default::default(),
                        motion: Default::default(),
                        enabled: true,
                        fades: Default::default(),
                        voice_care: Default::default(),
                        // Свойства по умолчанию.
                        style: ClipStyle::default(),
                        // В тесте нет анимируемых дорожек.
                        keyframes: crate::model::keyframe::ClipKeyframes::default(),
                        // В тесте нет effects.
                        effects: crate::model::creative::EffectStack::default(),
                        masks: crate::model::mask::MaskStack::default(),
                        // Клип ни с чем не связан.
                        link: None,
                    }],
                }],
                // Маркеров нет.
                markers: Vec::new(),
                // Переходов нет.
                transitions: Vec::new(),
            },
            compounds: Vec::new(),
            speech_fixes: Vec::new(),
        })
        .expect("документ должен собраться");
        // Печатаем файл.
        let bytes = encode(&project).expect("документ должен записаться");
        // Разбираем текст файла свободным деревом значений.
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).expect("файл обязан быть JSON");
        // Находим клип в тексте файла.
        let clip = &value["project"]["tracks"][0]["clips"][0];
        // Начало клипа записано тиками без округления.
        assert_eq!(
            clip["timeline"]["start_ticks"].as_i64(),
            Some(Time::try_from_secs_f64(1001.0 / 30000.0).unwrap().ticks())
        );
        // Скорость записана дробью 5/4: 1.25 не превращается в приближение.
        assert_eq!(clip["speed"]["numerator"].as_u64(), Some(5));
        assert_eq!(clip["speed"]["denominator"].as_u64(), Some(4));
        // Путь источника попал в файл.
        assert_eq!(
            value["project"]["sources"][0]["path"].as_str(),
            Some("/media/clip.mp4")
        );
    }
}
