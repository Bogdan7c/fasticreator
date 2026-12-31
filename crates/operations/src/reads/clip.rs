//! Клип целиком и строкой списка.
use super::parts::{MotionView, StackView, mask_names};
use crate::{
    report::object_name,
    wire::{
        Wire,
        amounts::{Degrees, FramePoint, Percent, Plain},
        care::{ClipBlur, ClipEnds, Fades, Steadiness, VoiceCare},
        clips::{Content, Stream, content_of},
        copies::{Copies, Mark},
        graphics::{Beside, Matte, OutsideValue},
        ids::{ClipRef, Key},
        is_default,
        keys::{PathKey, Repeat},
        knobs::KnobValues,
        leads::Lead,
        look::Look,
        pace::{Pace, SpeedRendering},
        physics::Physics,
        project::{FrameFit, PlacePart},
        text::{Overflow, Spot},
        time::{Length, SourceMoment, Span},
        tracking::Follow,
        tracks::{KnobTracks, tracks_of},
    },
};
use document::model::{
    belonging::Belonging,
    clip_style::StyleEdit,
    difference::DocumentObject,
    frame_place::OwnPlace,
    ids::{ClipId, TrackId},
    keyframe::{ClipKeyframes, StyleParameter},
    pins::Pins as ModelPins,
    project::{Clip, ClipContent, ClipMotion, Project},
    text::TextRoom,
};
use protocol::ObjectId;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;

/// Чем занят клип: одно слово вместо всего содержимого.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipKind {
    Media,
    Text,
    Shape,
    Particles,
    Matter,
    Force,
    Adjustment,
    Graphic,
    Group,
    Instrument,
}

impl ClipKind {
    pub(crate) const fn of(content: &ClipContent) -> Self {
        match content {
            ClipContent::Media(_) => Self::Media,
            ClipContent::Text { .. } => Self::Text,
            ClipContent::Shape(_) => Self::Shape,
            ClipContent::Simulation(_) => Self::Particles,
            ClipContent::Matter => Self::Matter,
            ClipContent::Force => Self::Force,
            ClipContent::Adjustment => Self::Adjustment,
            ClipContent::Compound(_) => Self::Graphic,
            ClipContent::Group { .. } => Self::Group,
            ClipContent::Instrument(_) => Self::Instrument,
        }
    }
}

/// Клип в списке.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ClipRow {
    pub clip: ObjectId,
    pub track: ObjectId,
    pub kind: ClipKind,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub timeline: Span,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<ObjectId>,
}

impl ClipRow {
    pub(crate) fn of(clip: &Clip, track: TrackId) -> Self {
        Self {
            clip: object_name(DocumentObject::Clip(clip.id())),
            track: object_name(DocumentObject::Track(track)),
            kind: ClipKind::of(clip.content()),
            name: clip.name().to_owned(),
            timeline: Span::write(&clip.timeline()),
            enabled: clip.enabled(),
            link: link_of(clip),
        }
    }
}

fn link_of(clip: &Clip) -> Option<ObjectId> {
    clip.link().map(|link| ObjectId::LinkGroup(link.value()))
}

/// Как клип проходит по своему материалу.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialWay {
    Forward,
    Reverse,
    /// Один и тот же кадр всю длину клипа.
    Hold,
}

/// Кому клип принадлежит и как родитель стоял, когда клип к нему привязали.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct BelongingView {
    /// Родитель; разрезанный — всеми своими кусками.
    pub pieces: Vec<ClipRef>,
    pub home: StanceView,
}

#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct StanceView {
    pub middle: FramePoint,
    /// Размер осей: единица — свой.
    pub scale: [Plain; 2],
    pub rotation: Degrees,
}

impl BelongingView {
    fn of(belonging: &Belonging) -> Self {
        let Belonging { pieces, home } = belonging;
        Self {
            pieces: pieces.iter().map(ClipRef::write).collect(),
            home: StanceView {
                middle: FramePoint::write(&home.middle),
                scale: home.scale.map(Plain),
                rotation: Degrees(home.rotation),
            },
        }
    }
}

/// Цвета графики, поменянные снаружи.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct PaintView {
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
}

/// То, чем эта копия графики отличается от самой графики.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct OutsideView {
    /// Свои тексты, картинки и значения ручек по именам.
    #[schemars(extend("x-content" = true))]
    pub values: BTreeMap<Key, OutsideValue>,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
}

/// Булавки клипа.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct PinsView {
    pub pins: Vec<Mark>,
    pub values: KnobValues,
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
}

impl PinsView {
    fn of(pins: &ModelPins) -> Self {
        let records = pins.records().map(|pin| Mark {
            number: pin.number.value(),
            label: pin.label,
        });
        Self {
            pins: records.collect(),
            values: KnobValues::write(pins.values()),
            animation: KnobTracks::write(pins.keyframes()),
        }
    }

    fn is_empty(&self) -> bool {
        self.pins.is_empty()
    }
}

/// Путь клипа по кадру: ключи его места и тот, кто его ведёт.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
pub struct PathView {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<PathKey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<Lead>,
}

impl PathView {
    fn of(keyframes: &ClipKeyframes) -> Self {
        let track = keyframes.path().track();
        Self {
            keys: track.keys().iter().map(PathKey::write).collect(),
            repeat: Wire::write(&track.repeat()),
            lead: keyframes.place_lead().map(Lead::write),
        }
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.lead.is_none()
    }
}

/// Место для строк титра.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct RoomView {
    /// Самая длинная строка, от ширины кадра.
    pub longest: Percent,
    pub overflow: Overflow,
    /// Меньше этой части своего размера буквы не ужимаются.
    pub smallest: Percent,
    /// В сколько строк ужимать каждый абзац.
    pub most_lines: Plain,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Spot>,
}

impl RoomView {
    fn of(room: &TextRoom) -> Self {
        let TextRoom {
            longest,
            overflow,
            smallest,
            most_lines,
            hold,
        } = room;
        Self {
            longest: Percent(*longest),
            overflow: Overflow::write(overflow),
            smallest: Percent(*smallest),
            most_lines: Plain(*most_lines),
            hold: Wire::write(hold),
        }
    }
}

/// Своё у клипа в том формате кадра, из которого его читают.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct FormatView {
    pub fit: FrameFit,
    /// Что из места поправили руками именно здесь.
    pub parts: Vec<PlacePart>,
    pub is_shown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<RoomView>,
}

impl FormatView {
    fn of(own: &OwnPlace) -> Self {
        Self {
            fit: FrameFit::write(&own.fit),
            parts: own.parts().map(|part| PlacePart::write(&part)).collect(),
            is_shown: own.place().is_shown,
            room: own.place().room.as_ref().map(RoomView::of),
        }
    }
}

/// Клип целиком. Имена полей те же, что во входе команд, которые их меняют.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema)]
pub struct ClipView {
    pub clip: ObjectId,
    pub track: ObjectId,
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub content: Content,
    /// Какой поток материала берёт клип.
    pub stream: Stream,
    pub timeline: Span,
    pub source_start: SourceMoment,
    pub speed: Pace,
    pub speed_rendering: SpeedRendering,
    /// Идёт ли материал вперёд, назад или стоит.
    pub motion: MaterialWay,
    pub enabled: bool,
    pub fades: Fades,
    /// Вид клипа. Анимированное здесь стоит на своём постоянном значении.
    pub look: Look,
    /// Ключи и ведущие ручек вида, кроме места.
    #[serde(skip_serializing_if = "KnobTracks::is_empty")]
    pub animation: KnobTracks,
    #[serde(skip_serializing_if = "PathView::is_empty")]
    pub path: PathView,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionView>,
    pub ends: ClipEnds,
    pub blur: ClipBlur,
    pub voice_care: VoiceCare,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steadiness: Option<Steadiness>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<ObjectId>,
    /// Кому клип принадлежит.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub belonging: Option<BelongingView>,
    /// Кто лежит внутри этого клипа, прямо или через других: состав группы, титр при плашке.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<ObjectId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beside: Option<Beside>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matte: Option<Matte>,
    /// Для каких клипов этот — маска. Виден ли он сам, говорит `matte.shows_source` у них.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<ObjectId>,
    /// За каким предметом клип едет.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
    #[serde(skip_serializing_if = "StackView::is_empty")]
    pub effects: StackView,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<ObjectId>,
    /// Маски формы, которую клип показывает другим.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub silhouette: Vec<ObjectId>,
    #[serde(skip_serializing_if = "PinsView::is_empty")]
    pub pins: PinsView,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copies: Option<Copies>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub physics: Option<Physics>,
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub repaint: PaintView,
    #[serde(skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub outside: OutsideView,
    /// Длина содержимого, на которую клип растянул графику.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_length: Option<Length>,
    /// Булавки, зоны копий и силы частиц: по этим именам их читают и правят.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<ObjectId>,
    /// Есть, только когда клип читают из дополнительного формата и своё у него там есть.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatView>,
}

/// Вид со всеми полями: у чтения неназванных свойств не бывает.
fn whole_look(clip: &Clip) -> Look {
    let style = clip.style();
    let numbers = StyleParameter::ALL
        .into_iter()
        .map(|parameter| StyleEdit::Number(parameter, f64::from(parameter.read(style))));
    let flags = [
        StyleEdit::Pivot(style.pivot),
        StyleEdit::SeparateAxes(style.separate_axes),
        StyleEdit::UniformScale(style.uniform_scale),
        StyleEdit::Blend(style.blend),
        StyleEdit::Stabilize(style.stabilize),
        StyleEdit::Denoise(style.denoise),
        StyleEdit::Detail(style.detail),
        StyleEdit::AutoReframe(style.auto_reframe),
    ];
    let edits: Vec<_> = numbers.chain(flags).collect();
    crate::wire::look::look_of(&edits)
}

impl ClipView {
    pub(crate) fn of(project: &Project, clip: &Clip, track: TrackId) -> Self {
        let format = project.place().format;
        let name = |clip: ClipId| object_name(DocumentObject::Clip(clip));
        let cut = project.cut_by(clip.id());
        let own = format.and_then(|format| clip.frames().own(format));
        Self {
            clip: object_name(DocumentObject::Clip(clip.id())),
            track: object_name(DocumentObject::Track(track)),
            name: clip.name().to_owned(),
            content: content_of(clip.content(), clip.text_presentation(), clip.stream()),
            stream: Stream::write(&clip.stream()),
            timeline: Span::write(&clip.timeline()),
            source_start: SourceMoment::write(&clip.source_start()),
            speed: Pace::write(clip.speed()),
            speed_rendering: SpeedRendering::write(&clip.speed_rendering()),
            motion: match clip.motion() {
                ClipMotion::Forward => MaterialWay::Forward,
                ClipMotion::Reverse => MaterialWay::Reverse,
                ClipMotion::Hold => MaterialWay::Hold,
            },
            enabled: clip.enabled(),
            fades: Fades::write(&clip.fades()),
            look: whole_look(clip),
            animation: tracks_of(
                clip.keyframes().iter(),
                clip.keyframes().leads(),
                |parameter| parameter.described().key(),
            ),
            path: PathView::of(clip.keyframes()),
            motions: clip
                .motions()
                .as_slice()
                .iter()
                .map(MotionView::of)
                .collect(),
            ends: ClipEnds::write(&clip.ends()),
            blur: ClipBlur::write(&clip.blur()),
            voice_care: VoiceCare::write(&clip.voice_care()),
            steadiness: clip.steadiness().map(Steadiness::write),
            link: link_of(clip),
            belonging: clip.belonging().map(BelongingView::of),
            members: project
                .members_of(clip.id())
                .into_iter()
                .map(name)
                .collect(),
            beside: clip.beside().map(Beside::write),
            matte: clip.matte().map(Matte::write),
            cuts: cut.into_iter().map(|cut| name(cut.id())).collect(),
            follow: clip.follow().map(Follow::write),
            effects: StackView::of(clip.effects()),
            masks: mask_names(clip.masks().masks()),
            silhouette: mask_names(clip.silhouette().masks()),
            pins: clip.pins().map(PinsView::of).unwrap_or_default(),
            copies: clip.copies().map(Copies::write),
            physics: clip.physics().map(Physics::write),
            repaint: clip
                .repaint()
                .map_or_else(PaintView::default, |repaint| PaintView {
                    values: KnobValues::write(repaint.values()),
                    animation: KnobTracks::write(repaint.keyframes()),
                }),
            outside: outside_view(clip),
            content_length: clip.content_length().map(|length| Length::write(&length)),
            marks: marks_of(clip),
            format: own.map(FormatView::of),
        }
    }
}

fn marks_of(clip: &Clip) -> Vec<ObjectId> {
    let id = clip.id();
    let pins = clip.pins().into_iter().flat_map(ModelPins::numbers);
    let pins = pins.map(|pin| DocumentObject::Pin { clip: id, pin });
    let zones = clip.copies().into_iter().flat_map(|own| own.zones());
    let zones = zones.map(|zone| DocumentObject::Zone { clip: id, zone });
    let forces = clip.simulation().into_iter().flat_map(|own| own.forces());
    let forces = forces.map(|force| DocumentObject::Force { clip: id, force });
    pins.chain(zones).chain(forces).map(object_name).collect()
}

fn outside_view(clip: &Clip) -> OutsideView {
    use document::model::outside::OutsideValue as Value;
    let Some(outside) = clip.outside() else {
        return OutsideView::default();
    };
    let words = outside.words().iter();
    let words = words.map(|(id, words)| (*id, Value::Words(words.clone())));
    let pictures = outside.pictures().iter();
    let pictures = pictures.map(|(id, media)| (*id, Value::Picture(*media)));
    let values = outside.values().iter();
    let values = values.map(|(id, value)| (*id, Value::Knob(value.clone())));
    let all = words.chain(pictures).chain(values);
    OutsideView {
        values: all
            .map(|(id, value)| (Key::write(&id), OutsideValue::write(&value)))
            .collect(),
        animation: KnobTracks::write(outside.keyframes()),
    }
}
