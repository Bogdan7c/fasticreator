//! Превращение документа в байты файла проекта.
//! Здесь нет обращения к диску: кодирование — чистое преобразование, поэтому ошибка
//! сериализации не может испортить уже записанный файл.

// Импортируем вид анимации и свойства клипа: их записывает инспектор.
use super::belonging::{belonging_file, beside_file, matte_file, numbers_file};
use super::drawings::{drawing_file, origin_file};
use super::music::{band_files, music_file, performance_file};
use super::numbers::Number;
use super::schema::{ClipBlurFile, ClipEndsFile, KeepEndsFile};
use super::schema::{ClipMotionFile, FadesFile, SoundRoleFile};
use super::schema::{CopiesFile, GripFile, PhysicsFile, PinsFile, RepaintFile};
use super::speed::speed_points_file;
use super::steadiness::steadiness_file;
use super::tables::table_file;
use super::text::text_presentation_file;
use super::tracking::{follow_file, object_file};
use crate::model::blend::BlendMode;
use crate::model::clip_style::ClipStyle;
use crate::model::copies::ZoneNumber;
use crate::model::creative::Transition;
use crate::model::motion_blur::ClipBlur;
use crate::model::physics::Physics;
use crate::model::project::ClipMotion;
use crate::model::project::{ClipEnds, EndMarks};
use crate::model::settings::KeepEnds;
use crate::model::shape::Shape;
use crate::model::sound_care::{RoleChoice, SoundRole};
use property::{Form, KnobValue};
// Импортируем типы дорожек: вид дорожки записывается словом.
use crate::model::media::MediaKind;
// Импортируем типы документа, которые описывает файл.
use crate::model::project::{Clip, ClipContent, Project, SequenceId, Track, TrackKind};
// Импортируем настройки проекта: размер кадра, частота и звук.
use crate::model::settings::{FrameRate, ProjectSettings};
use crate::model::window_view::WindowView;
// Импортируем полуоткрытые интервалы: в файл они попадают началом и концом в тиках.
use crate::model::time::TimeRange;

// Импортируем причину отказа записи.
use super::compounds::{MontageFile, compound_files, montage_file};
use super::effects::{copy_files, effect_file, effect_kind_file, folder_file};
use super::error::WriteError;
use super::formats::{format_file, places_file, size_file, zone_file};
use super::keyframes::{
    LegacyKeyframesFile, knob_animation_file, path_file, repeat_file, style_animation_file,
};
use super::knobs::{KnobValuesFile, knob_values_file};
use super::labels::labels_file;
use super::leads::lead_file;
use super::luts::lut_files;
use super::masks::masks_file;
use super::motions::motions_file;
use super::outside::choices_file;
use super::particles::particles_file;
use super::variants::{Variants, variants_file};
use super::{label::CopyLabel, marks::WorkMarks};
use crate::model::identity::ProjectIdentity;
// Импортируем структуры файла и его константы.
use super::schema::{
    AudioFile, ClipContentFile, ClipFile, FORMAT_NAME, FORMAT_VERSION, FileEnvelope, FrameRateFile,
    FrameSizeFile, IdentityFile, MarkerFile, MediaKindFile, MediaStreamsFile, ProjectFile,
    RangeFile, RationalFile, SettingsFile, SourceFile, SpeechFixFile, StyleFile, TrackFile,
    TrackKindFile, TransitionFile,
};

use std::path::PathBuf;

/// Что записывают: проект целиком или выдержку из него.
#[derive(Debug, Clone, Copy)]
pub struct ProjectRecord<'a> {
    document: &'a Project,
    identity: Option<ProjectIdentity>,
    view: WindowView,
    next_number: Option<u64>,
    variants: Option<&'a Variants>,
    marks: Option<&'a WorkMarks>,
    copy: Option<&'a CopyLabel>,
    physics_left_at: &'a [PathBuf],
}

impl<'a> ProjectRecord<'a> {
    /// Файл проекта: он помнит, кто этот проект и какие номера в нём уже выдавали.
    pub fn of_project(document: &'a Project, identity: Option<ProjectIdentity>) -> Self {
        Self {
            document,
            identity,
            view: WindowView::USUAL,
            next_number: Some(document.free_number()),
            variants: None,
            marks: None,
            copy: None,
            physics_left_at: &[],
        }
    }

    /// То же вместе с тем, как на проект смотрели.
    #[must_use]
    pub const fn seen_as(self, view: WindowView) -> Self {
        Self { view, ..self }
    }

    /// То же вместе с рабочими ветками.
    #[must_use]
    pub const fn with_variants(self, variants: &'a Variants) -> Self {
        Self {
            variants: Some(variants),
            ..self
        }
    }

    /// То же вместе с тем, какая работа в эту запись вошла.
    #[must_use]
    pub const fn marked(self, marks: &'a WorkMarks) -> Self {
        Self {
            marks: Some(marks),
            ..self
        }
    }

    /// То же, но это копия, а не дом проекта.
    #[must_use]
    pub(super) const fn as_copy(self, label: &'a CopyLabel) -> Self {
        Self {
            copy: Some(label),
            ..self
        }
    }

    /// То же, а посчитанная физика осталась рядом с этими прежними файлами проекта: следующее открытие предложит её довезти.
    #[must_use]
    pub const fn with_physics_left_at(self, files: &'a [PathBuf]) -> Self {
        Self {
            physics_left_at: files,
            ..self
        }
    }

    /// То же, но счёт номеров ушёл дальше, чем знает сам документ.
    #[must_use]
    pub(super) const fn counted_to(self, reached: u64) -> Self {
        let next_number = Some(reached);
        Self {
            next_number,
            ..self
        }
    }

    /// Документ для шаблона или помощника. Счётчику номеров там делать нечего, а от посторонних правок проекта запись
    /// менялась бы, и тот же шаблон выглядел бы новым изданием.
    pub const fn excerpt(document: &'a Project) -> Self {
        Self {
            document,
            identity: None,
            view: WindowView::USUAL,
            next_number: None,
            variants: None,
            marks: None,
            copy: None,
            physics_left_at: &[],
        }
    }
}

impl<'a> From<&'a Project> for ProjectRecord<'a> {
    fn from(document: &'a Project) -> Self {
        Self::of_project(document, None)
    }
}

// Превращаем документ в текст файла проекта.
pub fn encode<'a>(record: impl Into<ProjectRecord<'a>>) -> Result<Vec<u8>, WriteError> {
    let ProjectRecord {
        document,
        identity,
        view,
        next_number,
        variants,
        marks,
        copy,
        physics_left_at,
    } = record.into();
    let project = project_file(document, next_number);
    // Счёт номеров у веток общий с главной, поэтому и записан он у них одинаково: отличием он не станет.
    let of_variant = |document: &Project| project_file(document, next_number);
    let variants = variants.map(|variants| variants_file(&project, variants, of_variant));
    let variants = variants.transpose()?.flatten();
    // Собираем конверт: шапка с версией плюс описание документа.
    let envelope = FileEnvelope {
        // Имя формата отличает наш файл от чужого.
        format: FORMAT_NAME.to_string(),
        // Версия формата растёт при изменении смысла полей.
        version: FORMAT_VERSION,
        identity: identity.map(|identity| IdentityFile {
            id: identity.id.to_string(),
            copied_from: identity.copied_from.map(|id| id.to_string()),
        }),
        view: (view != WindowView::USUAL).then(|| view.into()),
        marks: marks.cloned().unwrap_or_default(),
        copy: copy.cloned(),
        // Описание документа.
        project,
        variants,
        physics_left_at: physics_left_at
            .iter()
            .map(|file| file.to_string_lossy().into_owned())
            .collect(),
    };
    // Печатаем читаемый JSON: файл проекта должен открываться глазами и сравниваться построчно.
    serde_json::to_vec_pretty(&envelope).map_err(WriteError::not_serializable)
}

/// Готовый текст файла: собран в памяти, на диск ещё не лёг. У большого проекта это самая долгая часть записи, и там, где диска ждут не
/// дольше срока, её делают заранее.
#[derive(Clone, PartialEq, Eq)]
pub struct PreparedFile(Vec<u8>);

impl PreparedFile {
    pub fn of<'a>(record: impl Into<ProjectRecord<'a>>) -> Result<Self, WriteError> {
        encode(record).map(Self)
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Он же, а в этом месте стоит вот что той же длины.
    pub(super) fn with(&self, place: std::ops::Range<usize>, other: &[u8]) -> Self {
        let mut bytes = self.0.clone();
        bytes[place].copy_from_slice(other);
        Self(bytes)
    }

    /// Каким будет отпечаток файла, когда это в него ляжет.
    pub fn print(&self) -> super::FilePrint {
        super::FilePrint::of(&self.0)
    }
}

impl std::fmt::Debug for PreparedFile {
    /// Проект целиком в журнале никому не нужен.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "PreparedFile({} bytes)", self.0.len())
    }
}

// Описываем документ целиком.
pub(super) fn project_file(project: &Project, next_number: Option<u64>) -> ProjectFile {
    // Файл всегда описывает главный монтаж, даже если сейчас открыт составной клип.
    let MontageFile {
        tracks,
        markers,
        transitions,
    } = project
        .montage(SequenceId::Root)
        .map(montage_file)
        .unwrap_or_default();
    let (instruments, patterns) = band_files(project.band());
    ProjectFile {
        next_number: next_number.map(Into::into),
        settings: settings_file(project.settings()),
        formats: project.formats().iter().map(format_file).collect(),
        safe_zone: project.formats().main_zone().map(zone_file),
        sources: project.media_sources().iter().map(source_file).collect(),
        tracks,
        markers,
        transitions,
        compounds: compound_files(project),
        luts: lut_files(project),
        effects: copy_files(project),
        speech_fixes: project
            .speech_fixes()
            .iter()
            .map(|(source, fix)| SpeechFixFile {
                source: source.into(),
                start_ticks: fix.start().ticks(),
                end_ticks: fix.end().ticks(),
                text: fix.text().to_owned(),
            })
            .collect(),
        objects: project.tracked_objects().iter().map(object_file).collect(),
        tables: project.tables().iter().map(table_file).collect(),
        instruments,
        patterns,
        music: Some(music_file(project.music())),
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
        material_frame: (settings.material_frame() != settings.frame_size())
            .then(|| size_file(settings.material_frame())),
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
        preview_quality: None,
        keep_ends: match settings.keep_ends() {
            KeepEnds::Graphics => KeepEndsFile::Graphics,
            KeepEnds::Everything => KeepEndsFile::Everything,
            KeepEnds::Nothing => KeepEndsFile::Nothing,
        },
        motion_blur: settings.motion_blur().into(),
    }
}

/// `None` — клип ведёт себя, как принято в проекте.
fn clip_ends_file(ends: ClipEnds) -> Option<ClipEndsFile> {
    match ends {
        ClipEnds::ByKind => None,
        ClipEnds::Loose => Some(ClipEndsFile::Loose),
        ClipEnds::Kept(EndMarks::Auto) => Some(ClipEndsFile::Auto),
        ClipEnds::Kept(EndMarks::Placed(lengths)) => Some(ClipEndsFile::Placed {
            entrance_ticks: lengths.entrance.ticks(),
            exit_ticks: lengths.exit.ticks(),
        }),
    }
}

/// `None` — смаз как в проекте.
fn clip_blur_file(blur: ClipBlur) -> Option<ClipBlurFile> {
    match blur {
        ClipBlur::ByProject => None,
        ClipBlur::Off => Some(ClipBlurFile::Off),
        ClipBlur::Own(angle) => Some(ClipBlurFile::Shutter(angle.degrees())),
    }
}

// Описываем медиаисточник.
fn source_file(source: &crate::model::media::MediaSource) -> SourceFile {
    // Собираем описание источника.
    SourceFile {
        // Устойчивый идентификатор источника.
        id: source.id().into(),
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
        corrections: source
            .corrections()
            .instances()
            .iter()
            .map(effect_file)
            .collect(),
        // Путь к файлу материала, если он записан в документе.
        path: source.asset_path().map(str::to_string),
        content: source.content_mark().map(|mark| mark.to_string()),
        first_content: source
            .first_content_mark()
            .filter(|first| Some(*first) != source.content_mark())
            .map(|mark| mark.to_string()),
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
        id: track.id().into(),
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
pub(super) fn clip_file(clip: &Clip) -> ClipFile {
    // Собираем описание клипа.
    ClipFile {
        // Устойчивый идентификатор клипа.
        id: clip.id().into(),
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
            ClipContent::Text { .. }
            | ClipContent::Shape(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Force
            | ClipContent::Instrument(_)
            | ClipContent::Group { .. } => None,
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
            in_ticks: clip.asked_fades().fade_in().ticks(),
            out_ticks: clip.asked_fades().fade_out().ticks(),
        },
        motions: motions_file(clip.motions()),
        // Свойства клипа из инспектора.
        style: style_file(clip.style()),
        // Дорожки пишутся отдельно от постоянного style и сохраняют точные тики.
        animation: style_animation_file(clip.keyframes()),
        path: path_file(clip.keyframes().path()),
        path_repeat: repeat_file(clip.keyframes().path().track().repeat()),
        path_link: clip.keyframes().place_lead().map(lead_file),
        ends: clip_ends_file(clip.ends()),
        blur: clip_blur_file(clip.blur()),
        keyframes: LegacyKeyframesFile::default(),
        // Effects/filters сохраняют порядок, ID и enabled-state.
        effects: clip.effects().instances().iter().map(effect_file).collect(),
        effect_folders: clip.effects().folders().iter().map(folder_file).collect(),
        masks: masks_file(clip.masks()),
        silhouette: masks_file(clip.silhouette()),
        follow: clip.follow().map(follow_file),
        belongs_to: clip.belonging().map(belonging_file),
        beside: clip.beside().map(beside_file),
        matte: clip.matte().map(matte_file),
        pins: clip
            .pins()
            .filter(|pins| !pins.is_empty())
            .map(|pins| PinsFile {
                rests: pins
                    .rests()
                    .map(|(pin, rest)| (pin.value(), [rest.x, rest.y]))
                    .collect(),
                labels: labels_file(pins.records().map(|pin| (pin.number.value(), pin.label))),
                values: knob_values_file(pins.values()),
                animation: knob_animation_file(pins.keyframes()),
            }),
        copies: clip.copies().map(|copies| CopiesFile {
            guide: copies.guide().iter().map(|piece| piece.into()).collect(),
            zones: copies.zones().map(ZoneNumber::value).collect(),
            zone_labels: labels_file(
                copies
                    .labelled_zones()
                    .map(|(zone, label)| (zone.value(), label)),
            ),
            values: knob_values_file(copies.values()),
            animation: knob_animation_file(copies.keyframes()),
        }),
        physics: clip.physics().map(|physics| PhysicsFile {
            sound: physics.sound().map(Into::into),
            on_keys_from_ticks: physics.on_keys().map(|from| from.ticks()),
            named: physics.named().iter().map(|piece| piece.into()).collect(),
            grips: grips_file(physics),
            values: knob_values_file(physics.values()),
            animation: knob_animation_file(physics.keyframes()),
        }),
        repaint: clip
            .repaint()
            .map_or_else(RepaintFile::default, |repaint| RepaintFile {
                values: knob_values_file(repaint.values()),
                animation: knob_animation_file(repaint.keyframes()),
            }),
        outside: clip.outside().map(choices_file).unwrap_or_default(),
        content_ticks: clip.content_length().map(|length| length.ticks()),
        steadiness: clip.steadiness().map(steadiness_file),
        formats: places_file(clip),
        // Метка связи с другими экземплярами того же материала.
        link: clip.link().map(|group| group.into()),
    }
}

pub(super) fn transition_file(transition: &Transition) -> TransitionFile {
    TransitionFile {
        id: transition.id().into(),
        outgoing: transition.joint().outgoing().map(Number::from),
        incoming: transition.joint().incoming().map(Number::from),
        duration_ticks: transition.duration().ticks(),
        kind: effect_kind_file(transition.kind()),
    }
}

// Описываем содержимое клипа.
fn clip_content_file(content: &ClipContent) -> ClipContentFile {
    // Сопоставляем содержимое варианту файла.
    match content {
        ClipContent::Force => ClipContentFile::Force,
        ClipContent::Matter => ClipContentFile::Matter,
        // Медиаклип ссылается на источник по идентификатору.
        ClipContent::Media(source) => ClipContentFile::Media {
            // Идентификатор источника.
            source: source.into(),
        },
        // Текстовый клип хранит собственный текст проекта.
        ClipContent::Text { text } => ClipContentFile::Text {
            // Текст клипа.
            text: text.clone(),
        },
        ClipContent::Shape(shape) => ClipContentFile::Shape {
            shape: shape.kind().key().to_owned(),
            values: shape_values(shape),
            animation: knob_animation_file(shape.keyframes()),
            drawing: shape.outlines().map_or_else(Vec::new, drawing_file),
            origin: shape.origin().map(origin_file),
            start_follow: shape.ties()[0].as_ref().map(follow_file).map(Box::new),
            end_follow: shape.ties()[1].as_ref().map(follow_file).map(Box::new),
            fits: numbers_file(shape.wraps()),
        },
        ClipContent::Simulation(simulation) => ClipContentFile::Particles {
            particles: Box::new(particles_file(simulation)),
        },
        ClipContent::Adjustment => ClipContentFile::Adjustment,
        ClipContent::Group { is_folded } => ClipContentFile::Group { folded: *is_folded },
        ClipContent::Compound(compound) => ClipContentFile::Compound {
            compound: compound.into(),
        },
        ClipContent::Instrument(performance) => ClipContentFile::Instrument {
            performance: Box::new(performance_file(performance)),
        },
    }
}

/// Ручки фигуры. Вид по имени уже записан рядом, и второй раз он не нужен.
fn shape_values(shape: &Shape) -> KnobValuesFile {
    let mut values = shape.values().clone();
    values.retain(|_, value| !matches!(value, KnobValue::Form(Form::Named(_))));
    knob_values_file(&values)
}

// Описываем свойства клипа из инспектора.
pub(super) fn style_file(style: &ClipStyle) -> StyleFile {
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
        pivot: [style.pivot.x, style.pivot.y],
        separate_axes: style.separate_axes,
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
        // Режим наложения.
        // Прежние версии требуют это поле, хотя ничего с ним не делали.
        blend: true,
        blend_mode: (style.blend != BlendMode::Normal).then(|| style.blend.key().to_owned()),
        // Стабилизация.
        stabilize: style.stabilize,
        // Подавление шума.
        denoise: style.denoise,
        detail: style.detail.into(),
        // Автоматическое кадрирование.
        auto_reframe: style.auto_reframe,
    }
}

// Описываем маркер линейки.
pub(super) fn marker_file(marker: &crate::model::marker::Marker) -> MarkerFile {
    // Собираем описание маркера.
    MarkerFile {
        // Устойчивый идентификатор маркера.
        id: marker.id().into(),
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

fn grips_file(physics: &Physics) -> std::collections::BTreeMap<usize, GripFile> {
    let grips = physics.grips().iter().enumerate();
    let held = grips.filter_map(|(end, grip)| {
        let grip = grip.as_ref()?;
        let file = GripFile {
            pieces: grip.pieces.iter().map(|piece| piece.into()).collect(),
            spot: [grip.spot.x, grip.spot.y],
        };
        Some((end, file))
    });
    held.collect()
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
            formats: Default::default(),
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
                corrections: Default::default(),
                asset_path: Some("/media/clip.mp4".to_string()),
                content: [None; 2],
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
                        frames: Default::default(),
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
                        motions: Default::default(),
                        ends: Default::default(),
                        blur: Default::default(),
                        enabled: true,
                        fades: Default::default(),
                        voice_care: Default::default(),
                        steadiness: None,
                        // Свойства по умолчанию.
                        style: ClipStyle::default(),
                        // В тесте нет анимируемых дорожек.
                        keyframes: crate::model::keyframe::ClipKeyframes::default(),
                        // В тесте нет effects.
                        effects: crate::model::creative::EffectStack::default(),
                        masks: crate::model::mask::MaskStack::default(),
                        silhouette: crate::model::mask::MaskStack::default(),
                        follow: None,
                        belonging: None,
                        beside: None,
                        matte: None,
                        pins: Default::default(),
                        copies: None,
                        physics: None,
                        repaint: Default::default(),
                        outside: Default::default(),
                        content_length: None,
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
            objects: Vec::new(),
            tables: Vec::new(),
            instruments: Vec::new(),
            patterns: Vec::new(),
            music: Default::default(),
            next_number: None,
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
