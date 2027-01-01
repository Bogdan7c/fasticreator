//! То, что лежит в проекте вне монтажа, и сам монтаж сверху: дорожки, маркеры, переходы.
use super::music::MusicView;
use super::parts::{EffectKindView, StackView, effect_values};
use crate::{
    report::object_name,
    wire::{
        Wire,
        amounts::{Balance, Decibels},
        charts::ChartSpec,
        clips::TrackKind,
        graphics::{Joint, Socket, TemplateMark},
        ids::Key,
        knobs::KnobValues,
        media::{ContentMark, FrameRate, FrameSize, SourceColor, SpeechFix},
        project::{Ducking, SafeZone, Settings, TrackRole},
        shapes::DrawingFile,
        tables::{DecimalMark, TableFile},
        time::{EndLengths, Length, Moment, SourceMoment},
        tracking::{Outline, SurfaceFit, surface_of},
    },
};
use document::model::{
    chart::Chart,
    creative::Transition,
    difference::DocumentObject,
    marker::Marker,
    media::{MadeFrom as ModelMadeFrom, MediaSource, MediaStreams},
    project::{Compound, FrameFormat, Look, Project, Track},
    settings::SettingsEdit,
    table::Table,
    time::Time,
    tracking::TrackedObject,
};
use protocol::ObjectId;
use schemars::JsonSchema;
use serde::Serialize;

/// Исправление речи вместе с файлом, к которому относится.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct SpeechFixView {
    pub media: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub fix: SpeechFix,
}

/// Проект и открытый в этом месте монтаж.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ProjectView {
    /// Настройки целиком.
    pub settings: Settings,
    pub music: MusicView,
    /// Кадр, в котором лежит содержимое графики. Не названо — тот же, что у проекта.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material_frame: Option<FrameSize>,
    pub formats: Vec<ObjectId>,
    /// Места у краёв основного кадра, которые закроет площадка.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_zone: Option<SafeZone>,
    /// Где кончается последний клип открытого монтажа.
    pub duration: Length,
    /// Дорожки открытого монтажа сверху вниз.
    pub tracks: Vec<ObjectId>,
    pub counts: Counts,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speech_fixes: Vec<SpeechFixView>,
}

/// Сколько чего в проекте. Клипы, переходы и маркеры — в открытом монтаже.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Counts {
    pub media: usize,
    pub clips: usize,
    pub transitions: usize,
    pub markers: usize,
    pub graphics: usize,
    pub tables: usize,
    pub tracked_objects: usize,
    pub instruments: usize,
    pub patterns: usize,
}

fn all_settings(project: &Project) -> Settings {
    let settings = project.settings();
    let (audio, blur) = (settings.audio(), settings.motion_blur());
    Settings::write(&vec![
        SettingsEdit::FrameSize(settings.frame_size()),
        SettingsEdit::FrameRate(settings.frame_rate()),
        SettingsEdit::SampleRate(audio.sample_rate_hz()),
        SettingsEdit::Channels(audio.channels()),
        SettingsEdit::Master(audio.master()),
        SettingsEdit::Ceiling(audio.ceiling()),
        SettingsEdit::KeepEnds(settings.keep_ends()),
        SettingsEdit::BlursMotion(blur.enabled),
        SettingsEdit::ShutterAngle(blur.angle),
        SettingsEdit::BlurSamples(blur.samples),
    ])
}

impl ProjectView {
    pub(crate) fn of(project: &Project) -> Self {
        let settings = project.settings();
        let material = settings.material_frame();
        let formats = project.formats().iter();
        let fixes = project.speech_fixes().iter();
        Self {
            settings: all_settings(project),
            music: MusicView::of(project.music()),
            material_frame: (material != settings.frame_size())
                .then(|| FrameSize::write(&material)),
            formats: formats
                .map(|format| object_name(DocumentObject::Format(format.id())))
                .collect(),
            main_zone: project.formats().main_zone().map(SafeZone::write),
            duration: Length::write(&project.content_duration()),
            tracks: project.tracks().iter().map(track_name).collect(),
            counts: Counts {
                media: project.media_sources().len(),
                clips: project.clip_count(),
                transitions: project.transitions().len(),
                markers: project.markers().len(),
                graphics: project.compounds().len(),
                tables: project.tables().iter().count(),
                tracked_objects: project.tracked_objects().iter().count(),
                instruments: project.instruments().iter().count(),
                patterns: project.patterns().iter().count(),
            },
            speech_fixes: fixes
                .map(|(media, fix)| SpeechFixView {
                    media: object_name(DocumentObject::Media(media)),
                    fix: SpeechFix::write(fix),
                })
                .collect(),
        }
    }
}

fn track_name(track: &Track) -> ObjectId {
    object_name(DocumentObject::Track(track.id()))
}

/// Дорожка монтажа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TrackView {
    pub track: ObjectId,
    pub kind: TrackKind,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    /// Главная ли это дорожка: остальные держатся за её клипы.
    pub is_main: bool,
    pub visible: bool,
    pub locked: bool,
    pub muted: bool,
    /// Молчат ли её клипы: дорожка выключена или слушают соло других. Соло там, где звучать нечему, никого не глушит.
    pub is_silenced: bool,
    pub mix: MixView,
    pub clips: usize,
    #[serde(skip_serializing_if = "StackView::is_empty")]
    pub effects: StackView,
}

/// Как дорожка входит в общий звук.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MixView {
    pub volume: Decibels,
    pub balance: Balance,
    pub solo: bool,
    pub role: TrackRole,
    pub ducking: Ducking,
}

impl TrackView {
    /// `project` стоит на том монтаже, в котором лежит дорожка.
    pub(crate) fn of(project: &Project, track: &Track) -> Self {
        let mix = track.mix();
        Self {
            track: track_name(track),
            kind: TrackKind::write(&track.kind()),
            name: track.name().to_owned(),
            is_main: project.is_main_track(track.id()),
            visible: track.visible(),
            locked: track.locked(),
            muted: track.muted(),
            is_silenced: project.is_silenced(track, project.tracks()),
            mix: MixView {
                volume: Decibels::write(&mix.volume),
                balance: Balance::write(&mix.balance),
                solo: mix.solo,
                role: TrackRole::write(&mix.role),
                ducking: Ducking::write(&mix.ducking),
            },
            clips: track.clips().len(),
            effects: StackView::of(track.effects()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct MarkerView {
    pub marker: ObjectId,
    pub at: Moment,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub name: Option<String>,
}

impl MarkerView {
    pub(crate) fn of(marker: &Marker) -> Self {
        Self {
            marker: object_name(DocumentObject::Marker(marker.id())),
            at: Moment::write(&marker.at()),
            name: marker.name().map(str::to_owned),
        }
    }
}

/// Переход между двумя клипами.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TransitionView {
    pub transition: ObjectId,
    pub joint: Joint,
    pub duration: Length,
    pub kind: TransitionKindView,
}

/// Каким эффектом переход нарисован и как стоят его ручки.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TransitionKindView {
    pub effect: EffectKindView,
    pub values: KnobValues,
}

impl TransitionView {
    pub(crate) fn of(transition: &Transition) -> Self {
        Self {
            transition: object_name(DocumentObject::Transition(transition.id())),
            joint: Joint::write(&transition.joint()),
            duration: Length::write(&transition.duration()),
            kind: TransitionKindView {
                effect: EffectKindView::of(transition.kind()),
                values: effect_values(transition.kind()),
            },
        }
    }
}

/// Что есть в материале: картинка, звук или и то и другое.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StreamsView {
    pub video: bool,
    pub audio: bool,
}

impl From<MediaStreams> for StreamsView {
    fn from(streams: MediaStreams) -> Self {
        Self {
            video: streams.video,
            audio: streams.audio,
        }
    }
}

/// Файл библиотеки.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct MediaView {
    pub media: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub path: Option<String>,
    pub streams: StreamsView,
    pub duration: Length,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_size: Option<FrameSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    pub is_still: bool,
    pub color: SourceColor,
    /// Примета содержимого файла. Нет её — файл ещё не смотрели.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentMark>,
    /// Правки, общие для всех клипов этого файла.
    #[serde(skip_serializing_if = "StackView::is_empty")]
    pub effects: StackView,
}

impl MediaView {
    pub(crate) fn of(media: &MediaSource) -> Self {
        Self {
            media: object_name(DocumentObject::Media(media.id())),
            name: media.name().to_owned(),
            path: media.asset_path().map(str::to_owned),
            streams: media.streams().into(),
            duration: Length::write(&media.duration()),
            frame_size: Wire::write(&media.frame_size()),
            frame_rate: Wire::write(&media.frame_rate()),
            is_still: media.is_still(),
            color: SourceColor::write(&media.color()),
            content: Wire::write(&media.content_mark()),
            effects: StackView::of(media.corrections()),
        }
    }
}

/// Ручка, которую графика показывает снаружи.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct OutsideKnobView {
    pub knob: Key,
    /// Имя, которое дал человек. Не названо — подобрала программа.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub name: Option<String>,
    /// Клип внутри могли разрезать: тогда здесь все его куски.
    pub sockets: Vec<Socket>,
    pub is_shown: bool,
}

/// Диаграмма: её настройки и строки, которые нарисованы сейчас.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ChartView {
    pub spec: ChartSpec,
    #[schemars(extend("x-content" = true))]
    pub rows: Vec<ChartRowView>,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ChartRowView {
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub value: f64,
}

impl ChartView {
    fn of(chart: &Chart) -> Self {
        let rows = chart.rows.iter().map(|row| ChartRowView {
            name: row.name.clone(),
            value: row.value,
        });
        Self {
            spec: ChartSpec::write(&chart.spec),
            rows: rows.collect(),
        }
    }
}

/// Графика: монтаж внутри монтажа.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct GraphicView {
    pub graphic: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub length: Length,
    pub streams: StreamsView,
    /// Кадр содержимого. Не назван — тот же, что у проекта.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<FrameSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<EndLengths>,
    /// Виды по порядку показа. Пусто — вид один.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<ObjectId>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<OutsideKnobView>,
    /// Файл, из которого графика пришла.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub file: Option<DrawingFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<TemplateMark>,
    /// Клипы, которые её показывают, во всех монтажах проекта. Правка содержимого видна в каждом.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<ObjectId>,
}

impl GraphicView {
    pub(crate) fn of(project: &Project, graphic: &Compound) -> Self {
        let id = graphic.id();
        let clips = project.clips_everywhere();
        let clips = clips.filter(|clip| clip.compound() == Some(id));
        let looks = graphic.looks().iter();
        let looks = looks.map(|look| {
            object_name(DocumentObject::Look {
                compound: id,
                look: look.id(),
            })
        });
        let outside = graphic.outside().iter().map(|knob| OutsideKnobView {
            knob: Key::write(&knob.id),
            name: knob.name.clone(),
            sockets: knob.sockets.iter().map(Socket::write).collect(),
            is_shown: knob.is_shown,
        });
        Self {
            graphic: object_name(DocumentObject::Compound(id)),
            name: graphic.name().to_owned(),
            length: Length::write(&graphic.length()),
            streams: graphic.streams().into(),
            frame: Wire::write(&graphic.frame()),
            ends: Wire::write(&graphic.ends()),
            looks: looks.collect(),
            outside: outside.collect(),
            file: graphic.file().map(DrawingFile::write),
            chart: graphic.chart().map(ChartView::of),
            template: Wire::write(&graphic.template()),
            clips: clips
                .map(|clip| object_name(DocumentObject::Clip(clip.id())))
                .collect(),
        }
    }
}

/// Вид графики.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct LookView {
    pub look: ObjectId,
    pub graphic: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    /// Клипы, у которых в этом виде есть своё.
    pub clips: Vec<ObjectId>,
}

impl LookView {
    pub(crate) fn of(graphic: &Compound, look: &Look) -> Self {
        let clips = look.clips();
        Self {
            look: object_name(DocumentObject::Look {
                compound: graphic.id(),
                look: look.id(),
            }),
            graphic: object_name(DocumentObject::Compound(graphic.id())),
            name: look.name().to_owned(),
            clips: clips
                .map(|clip| object_name(DocumentObject::Clip(clip.id())))
                .collect(),
        }
    }
}

/// Дополнительный формат кадра.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct FrameFormatView {
    pub format: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub size: FrameSize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<SafeZone>,
}

impl FrameFormatView {
    pub(crate) fn of(format: &FrameFormat) -> Self {
        Self {
            format: object_name(DocumentObject::Format(format.id())),
            name: format.name().to_owned(),
            size: FrameSize::write(&format.size()),
            zone: format.zone().map(SafeZone::write),
        }
    }
}

/// Таблица без строк: их отдаёт `table.rows` страницами.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TableView {
    pub table: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub sheet: SheetView,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-content" = true))]
    pub file: Option<TableFile>,
    /// Чем отделена дробная часть там, где этого не видно по самим числам.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<DecimalMark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SheetView {
    #[schemars(extend("x-content" = true))]
    pub columns: Vec<String>,
    pub rows: usize,
    /// Отпечаток содержимого: не изменился — строки перечитывать незачем.
    pub print: String,
}

/// Отпечаток ячеек. Нужен только чтобы заметить перемену, поэтому хватает шестидесяти четырёх бит.
fn print_of(sheet: &sheets::Sheet) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    sheet.columns().hash(&mut hasher);
    sheet.rows().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl TableView {
    pub(crate) fn of(table: &Table) -> Self {
        let sheet = table.sheet();
        Self {
            table: object_name(DocumentObject::Table(table.id())),
            name: table.name().to_owned(),
            sheet: SheetView {
                columns: sheet.columns().to_vec(),
                rows: sheet.rows().len(),
                print: print_of(sheet),
            },
            file: table.file().map(TableFile::write),
            mark: Wire::write(&table.mark()),
        }
    }
}

/// По какому видео это посчитано. Файл под прежним именем могли подменить другим.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MadeFrom {
    /// По тому, которое в файле и сейчас.
    CurrentVideo,
    /// По прежнему: на нынешнем оно может приходиться мимо.
    FormerVideo,
    /// Файл ещё не смотрели.
    Unknown,
}

impl From<ModelMadeFrom> for MadeFrom {
    fn from(model: ModelMadeFrom) -> Self {
        match model {
            ModelMadeFrom::Current => Self::CurrentVideo,
            ModelMadeFrom::Former => Self::FormerVideo,
            ModelMadeFrom::Unknown => Self::Unknown,
        }
    }
}

/// Отслеженный предмет без самого пути: его отдаёт `tracked_object.path` страницами.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct TrackedObjectView {
    pub object: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub source: ObjectId,
    pub drawn_at: SourceMoment,
    pub outline: Outline,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<SurfaceFit>,
    pub path: PathRange,
    /// Кадры, которые человек поправил или проверил сам.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checked: Vec<SourceMoment>,
    /// По какому видео найден путь.
    pub made_from: MadeFrom,
    /// Клип, на котором предмет показали: из двух копий одного видео едут за этой. Его могли уже убрать — тогда за ближайшей.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shown_on: Option<ObjectId>,
}

/// Сколько в пути точек, где он начинается и кончается.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema)]
pub struct PathRange {
    pub points: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<SourceMoment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<SourceMoment>,
    /// Отпечаток точек: не изменился — путь перечитывать незачем.
    pub print: String,
}

impl TrackedObjectView {
    pub(crate) fn of(object: &TrackedObject, project: &Project) -> Self {
        let points = object.path().points();
        let moment = |at: Time| SourceMoment::write(&at);
        Self {
            object: object_name(DocumentObject::Tracked(object.id())),
            name: object.name().to_owned(),
            source: object_name(DocumentObject::Media(object.source())),
            drawn_at: moment(object.drawn_at()),
            outline: Outline::write(object.outline()),
            surface: surface_of(object.surface()),
            path: PathRange {
                points: points.len(),
                first: points.first().map(|point| moment(point.from)),
                last: points.last().map(|point| moment(point.from)),
                print: print_of_path(points),
            },
            checked: object.checked().iter().map(|at| moment(*at)).collect(),
            made_from: project.path_made_from(object).into(),
            shown_on: (object.shown_on()).map(|clip| object_name(DocumentObject::Clip(clip))),
        }
    }
}

fn print_of_path(points: &[document::model::tracking::PathPoint]) -> String {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    for point in points {
        // Дроби в Rust не хешируются, а их запись однозначна.
        hasher.write(format!("{point:?}").as_bytes());
    }
    format!("{:016x}", hasher.finish())
}
