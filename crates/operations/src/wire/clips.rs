//! Клипы: что в них лежит, где они стоят и как идут по материалу.
use super::{
    Around, Wire,
    amounts::Ratio,
    field,
    ids::{ClipRef, CompoundRef, MediaRef, TrackRef},
    is_default,
    look::Look,
    mirror,
    motions::MotionKind,
    music::Performance,
    pace::read_speed,
    particles::Particles,
    physics::Physics,
    shapes::Shape,
    text::TextDesign,
    time::{Length, Moment, SourceMoment, Span, is_zero, zero},
};
use crate::{fault::Fault, refusals::fault_of_clip};
use document::model::{
    ids::ClipId,
    media::MediaKind,
    physics::{Physics as ModelPhysics, PhysicsRole},
    project::{
        ClipContent, ClipOpError, ClipSpec, ClipSpecParts, CutPlace as ModelCut,
        NewRow as ModelRow, Speed, TakePlace as ModelTake,
    },
    time::{Time, TimeRange},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mirror! {
    /// Едут ли вместе связанные клипы: картинка и её звук.
    #[derive(Copy, Default)]
    enum LinkPolicy = document::model::project::LinkPolicy {
        /// Связанные участвуют в правке вместе.
        #[default]
        PreserveLinks,
        /// Правится только названное.
        IgnoreLinks,
    }
}

mirror! {
    /// Что делать с пустым местом, которое осталось после правки.
    #[derive(Copy, Default)]
    enum GapPolicy = document::model::project::GapPolicy {
        /// Оставить пустым: остальной монтаж стоит на месте.
        #[default]
        Keep,
        /// Сомкнуть главную дорожку, остальные оставить.
        CloseOnMainTrack,
        /// Сомкнуть любую затронутую дорожку.
        Close,
    }
}

mirror! {
    enum ClipEdge = document::model::project::ClipEdge { Start, End }
}

mirror! {
    /// Поток файла: кадры или звук.
    #[derive(Copy)]
    enum Stream = document::model::media::MediaKind { Video, Audio }
}

mirror! {
    enum TrackKind = document::model::project::TrackKind { Video, Text, Audio }
}

mirror! {
    /// То, что лежит в библиотеке и может встать на дорожку.
    enum Material = document::model::project::Material {
        Media(media: MediaRef),
        Compound(compound: CompoundRef),
    }
}

mirror! {
    /// Как материал библиотеки входит в монтаж.
    enum SourceEdit = document::model::project::SourceEdit {
        /// Поверх монтажа в этой точке: ничего не сдвигается.
        Connect,
        /// Внутрь главной дорожки: всё, что правее точки, отъезжает.
        Insert,
        /// В конец главной дорожки.
        Append,
        /// На главную дорожку вместо того, что там лежит.
        Overwrite,
    }
}

mirror! {
    /// Место новой дорожки: список идёт сверху вниз, верхняя картинка закрывает нижнюю.
    enum NewTrackPlace = document::model::project::NewTrackPlace {
        Above(track: TrackRef),
        Bottom,
    }
}

mirror! {
    /// Куда встаёт основной клип.
    enum ClipPlace = document::model::project::MediaPlace {
        Track(track: TrackRef),
        NewTrack(place: NewTrackPlace),
    }
}

/// Что показывает клип.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    Media {
        media: MediaRef,
        /// Какой поток файла берёт клип.
        stream: Stream,
    },
    Text {
        #[schemars(extend("x-content" = true))]
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        design: Option<Box<TextDesign>>,
    },
    /// Фигура, нарисованная самим редактором.
    Shape(Box<Shape>),
    Particles(Box<Particles>),
    /// Вода, песок, снег. Ручки лежат в физике клипа.
    Matter,
    /// Ветер, тяжесть, вихрь. Ручки лежат в физике клипа.
    Force,
    /// Эффекты клипа меняют всё, что лежит под ним.
    Adjustment,
    /// Другой монтаж проекта, показанный одним клипом.
    Compound(CompoundRef),
    /// Группа ведёт клипы, которые ей принадлежат.
    Group {
        /// Спрятаны ли на таймлайне дорожки её клипов.
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        is_folded: bool,
    },
    /// Инструмент проекта играет ноты или отвечает на удары. Новый инструмент ставит `instrument.place`.
    Instrument(Box<Performance>),
}

/// Новый клип. Имя, скорость и вид можно не называть.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["motion.rejected", "physics.rejected", "speed.wrong"]))]
pub struct NewClip {
    pub content: Content,
    /// Место на таймлайне.
    pub timeline: Span,
    /// Подпись клипа. Не названа — по содержимому.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// С какого места материала клип начинается.
    #[serde(default = "zero::<SourceMoment>", skip_serializing_if = "is_zero")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub source_start: SourceMoment,
    /// Во сколько раз быстрее обычного.
    #[serde(default = "normal_speed", skip_serializing_if = "is_normal_speed")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub speed: Ratio,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionKind>,
    /// Место в кадре, размер и остальной вид. Не назван — посередине кадра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// Без неё не бывает только силы и вещества.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physics: Option<Box<Physics>>,
}

fn normal_speed() -> Ratio {
    Ratio::of(Speed::NORMAL.ratio())
}

fn is_normal_speed(speed: &Ratio) -> bool {
    *speed == normal_speed()
}

/// Имя клипа, которое дал бы редактор. Силу и вещество зовут по роли: «Wind», «Sand».
fn usual_name(
    content: &ClipContent,
    physics: Option<&ModelPhysics>,
    around: &Around<'_>,
) -> String {
    let project = around.project;
    let role = match physics.map(ModelPhysics::role) {
        Some(PhysicsRole::Force(force)) => Some(force.label()),
        Some(PhysicsRole::Joint(joint)) => Some(joint.label()),
        Some(PhysicsRole::Matter(matter)) => Some(matter.label()),
        _ => None,
    };
    match content {
        ClipContent::Media(media) => project
            .media_source(*media)
            .map_or_else(String::new, |source| source.name().to_owned()),
        ClipContent::Text { text } => text.lines().next().unwrap_or_default().to_owned(),
        ClipContent::Shape(shape) => shape.kind().label().to_owned(),
        ClipContent::Simulation(particles) => {
            use document::model::simulation::ParticlePreset;
            let preset = particles.preset().and_then(ParticlePreset::find);
            preset.map_or("Particles", ParticlePreset::name).to_owned()
        }
        ClipContent::Compound(compound) => project
            .compound(*compound)
            .map_or_else(String::new, |entry| entry.name().to_owned()),
        ClipContent::Matter => role.unwrap_or("Matter").to_owned(),
        ClipContent::Force => role.unwrap_or("Force").to_owned(),
        ClipContent::Instrument(own) => project
            .instruments()
            .get(own.instrument())
            .map_or_else(String::new, |known| known.name.clone()),
        ClipContent::Adjustment => "Adjustment".to_owned(),
        ClipContent::Group { .. } => "Group".to_owned(),
    }
}

impl Wire for NewClip {
    type Model = ClipSpec;

    fn read(self, around: &Around<'_>) -> Result<ClipSpec, Fault> {
        let timeline: TimeRange = field!(around, self.timeline, "timeline");
        // Ключи нового клипа обязаны лежать внутри него: с ключом за краем проект записался бы и не открылся.
        let around = &around.with_keys_within(timeline.duration());
        let mut text_design = None;
        let mut own_stream = MediaKind::Video;
        let read_content = |content: Content| -> Result<ClipContent, Fault> {
            Ok(match content {
                Content::Media { media, stream } => {
                    own_stream = stream.read(around)?;
                    let media = media.read(around).map_err(|fault| fault.inside("media"));
                    ClipContent::Media(media.map_err(|fault| fault.inside("media"))?)
                }
                Content::Text { text, design } => {
                    let design = design.map(|design| *design).unwrap_or_default();
                    let design = design.read_for(&text, around);
                    let design = design.map_err(|fault| fault.inside("design").inside("text"))?;
                    text_design = Some(Box::new(design));
                    ClipContent::Text { text }
                }
                Content::Shape(shape) => ClipContent::Shape(field!(around, shape, "shape")),
                Content::Particles(particles) => {
                    ClipContent::Simulation(field!(around, particles, "particles"))
                }
                Content::Matter => ClipContent::Matter,
                Content::Force => ClipContent::Force,
                Content::Adjustment => ClipContent::Adjustment,
                Content::Compound(compound) => {
                    ClipContent::Compound(field!(around, compound, "compound"))
                }
                Content::Group { is_folded } => ClipContent::Group { is_folded },
                Content::Instrument(own) => {
                    own_stream = MediaKind::Audio;
                    ClipContent::Instrument(field!(around, own, "instrument"))
                }
            })
        };
        let content = self.content;
        let content = { read_content }(content).map_err(|fault| fault.inside("content"))?;
        let mut source_start: Time = field!(around, self.source_start, "source_start");
        // Часы частиц и паттерна идут от своего начала, а не от нуля.
        let origin = match content {
            ClipContent::Simulation(_) => Some(document::model::simulation::Simulation::ORIGIN),
            ClipContent::Instrument(_) => Some(document::model::performance::Performance::ORIGIN),
            _ => None,
        };
        if let Some(origin) = origin.filter(|_| source_start == Time::ZERO) {
            source_start = origin;
        }
        let speed = read_speed(self.speed, around).map_err(|fault| fault.inside("speed"))?;
        let style = field!(around, self.look, "look");
        let physics: Option<Box<ModelPhysics>> = field!(around, self.physics, "physics");
        let name = self.name;
        let spec: ClipSpec = ClipSpecParts {
            name: name.unwrap_or_else(|| usual_name(&content, physics.as_deref(), around)),
            content,
            text: text_design,
            stream: own_stream,
            timeline,
            source_start,
            speed,
            motions: field!(around, self.motions, "motions"),
            style: style.map(Box::new),
            physics,
        }
        .into();
        match spec.unfit() {
            Some(error @ ClipOpError::PhysicsRejected) => {
                Err(fault_of_clip(error).inside("physics"))
            }
            Some(error) => Err(fault_of_clip(error).inside("motions")),
            None => Ok(spec),
        }
    }

    fn write(model: &ClipSpec) -> Self {
        let ClipSpecParts {
            name,
            content,
            text,
            stream,
            timeline,
            source_start,
            speed,
            motions,
            style,
            physics,
        } = model.parts();
        Self {
            content: content_of(&content, text.as_deref(), stream),
            timeline: Span::write(&timeline),
            name: Some(name),
            source_start: Wire::write(&source_start),
            speed: Ratio::of(speed.ratio()),
            motions: Wire::write(&motions),
            look: style.as_deref().map(Look::write),
            physics: Wire::write(&physics),
        }
    }
}

/// Содержимое клипа, каким его пишут.
pub(crate) fn content_of(
    content: &ClipContent,
    design: Option<&document::model::text::TextPresentation>,
    stream: MediaKind,
) -> Content {
    match content {
        ClipContent::Media(media) => Content::Media {
            media: MediaRef::write(media),
            stream: Stream::write(&stream),
        },
        ClipContent::Text { text } => Content::Text {
            text: text.clone(),
            design: design.map(TextDesign::write).map(Box::new),
        },
        ClipContent::Shape(shape) => Content::Shape(Wire::write(shape)),
        ClipContent::Simulation(particles) => Content::Particles(Wire::write(particles)),
        ClipContent::Matter => Content::Matter,
        ClipContent::Force => Content::Force,
        ClipContent::Adjustment => Content::Adjustment,
        ClipContent::Compound(compound) => Content::Compound(CompoundRef::write(compound)),
        ClipContent::Group { is_folded } => Content::Group {
            is_folded: *is_folded,
        },
        ClipContent::Instrument(own) => Content::Instrument(Wire::write(own)),
    }
}

/// Клип и его новое начало.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipStart {
    pub clip: ClipRef,
    pub start: Moment,
}

impl Wire for ClipStart {
    type Model = (ClipId, Time);

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok((
            field!(around, self.clip, "clip"),
            field!(around, self.start, "start"),
        ))
    }

    fn write((clip, start): &Self::Model) -> Self {
        Self {
            clip: Wire::write(clip),
            start: Wire::write(start),
        }
    }
}

mirror! {
    /// Новая дорожка и клипы, которые на неё встанут.
    struct NewRow = ModelRow {
        kind: TrackKind,
        place: NewTrackPlace,
        clips: Vec<ClipStart>,
    }
}

mirror! {
    /// Промежуток дорожки.
    struct Spot = document::model::project::TakenSpot {
        track: TrackRef,
        range: Span,
    }
}

mirror! {
    /// Вырезанное место между двумя соседними кусками одного материала.
    struct CutPlace = ModelCut {
        /// Кусок перед вырезанным местом.
        before: ClipRef,
        /// Какую часть вернуть. Время идёт от конца `before` с его скоростью.
        from: Length,
        to: Length,
    }
}

mirror! {
    /// Где на монтаже звучит дубль.
    struct TakePlace = ModelTake {
        timeline: Span,
        /// С какого места файла.
        source_start: SourceMoment,
    }
}
