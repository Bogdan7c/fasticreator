//! Ход клипа по материалу и точная подрезка.
use super::{
    Around, Wire,
    amounts::Ratio,
    clips::{ClipEdge, LinkPolicy},
    field,
    ids::ClipRef,
    is_default,
    keys::Easing,
    mirror,
    time::{Length, SourceMoment},
};
use crate::{fault::Fault, refusals::fault_of_model};
use document::model::{
    ids::ClipId,
    project::{ClipPace as ModelPace, FineTrim as ModelTrim, FineTrimKind, FineTrimPart, Speed},
    speed_curve::{SpeedCurve, SpeedPoint as ModelPoint, SpeedRamp as ModelRamp},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(super) fn read_speed(speed: Ratio, around: &Around<'_>) -> Result<Speed, Fault> {
    Speed::from_ratio(speed.read(around)?).map_err(fault_of_model)
}

/// Скорость клипа: сначала `speed`, а после каждой точки — своя.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["speed.wrong"]))]
pub struct Pace {
    /// Во сколько раз быстрее обычного.
    pub speed: Ratio,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<SpeedPoint>,
}

/// Точка, с которой начинается участок со своей скоростью.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpeedPoint {
    /// Момент материала.
    pub at: SourceMoment,
    pub speed: Ratio,
    pub ramp: SpeedRamp,
}

mirror! {
    /// Как скорость переходит через точку.
    struct SpeedRamp = ModelRamp {
        /// Сколько материала до точки занимает переход. Ноль с обеих сторон — рывок.
        before: Length,
        after: Length,
        #[serde(default, skip_serializing_if = "is_default")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        easing: Easing,
    }
}

impl Wire for SpeedPoint {
    type Model = ModelPoint;

    fn read(self, around: &Around<'_>) -> Result<ModelPoint, Fault> {
        Ok(ModelPoint {
            at: field!(around, self.at, "at"),
            speed: read_speed(self.speed, around).map_err(|fault| fault.inside("speed"))?,
            ramp: field!(around, self.ramp, "ramp"),
        })
    }

    fn write(model: &ModelPoint) -> Self {
        let ModelPoint { at, speed, ramp } = model;
        Self {
            at: Wire::write(at),
            speed: Ratio::of(speed.ratio()),
            ramp: SpeedRamp::write(ramp),
        }
    }
}

impl Wire for Pace {
    type Model = SpeedCurve;

    fn read(self, around: &Around<'_>) -> Result<SpeedCurve, Fault> {
        let speed = read_speed(self.speed, around).map_err(|fault| fault.inside("speed"))?;
        let points = field!(around, self.points, "points");
        SpeedCurve::new(speed, points).map_err(fault_of_model)
    }

    fn write(model: &SpeedCurve) -> Self {
        Self {
            speed: Ratio::of(model.first().ratio()),
            points: model.points().iter().map(SpeedPoint::write).collect(),
        }
    }
}

mirror! {
    /// Новый ход одного клипа.
    struct ClipPace = ModelPace {
        clip: ClipRef,
        speed: Pace,
    }
}

mirror! {
    /// Что делать с высотой звука, когда скорость не обычная.
    #[derive(Copy, Default)]
    enum SoundPitch = document::model::speed_curve::SoundPitch {
        /// Голос остаётся голосом: меняется только темп.
        #[default]
        Keep,
        /// Высота идёт за скоростью, как у пластинки.
        FollowSpeed,
    }
}

mirror! {
    /// Чем занять моменты, на которые у файла нет своего кадра.
    #[derive(Copy, Default)]
    enum FrameFill = document::model::speed_curve::FrameFill {
        /// Повторить ближайший кадр.
        #[default]
        Repeat,
        /// Смешать соседние.
        Blend,
        /// Нарисовать нейросетью.
        Smooth,
    }
}

mirror! {
    /// Как показывать и озвучивать клип, у которого скорость не обычная.
    struct SpeedRendering = document::model::speed_curve::SpeedRendering {
        #[serde(default)]
        pitch: SoundPitch,
        #[serde(default)]
        frames: FrameFill,
    }
}

/// Что двигают, не меняя общей длины монтажа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FineTrim {
    /// Склейку между двумя соседями: один короче, другой длиннее.
    Roll { left: ClipRef, right: ClipRef },
    /// Материал внутри клипа: сам клип стоит на месте.
    Slip { clip: ClipRef },
    /// Клип между соседями: они уступают ему место.
    Slide { clip: ClipRef },
}

impl Wire for FineTrim {
    type Model = FineTrimKind;

    fn read(self, around: &Around<'_>) -> Result<FineTrimKind, Fault> {
        Ok(match self {
            Self::Roll { left, right } => FineTrimKind::Roll {
                left: field!(around, left, "left"),
                right: field!(around, right, "right"),
            },
            Self::Slip { clip } => FineTrimKind::Slip {
                clip: field!(around, clip, "clip"),
            },
            Self::Slide { clip } => FineTrimKind::Slide {
                clip: field!(around, clip, "clip"),
            },
        })
    }

    fn write(model: &FineTrimKind) -> Self {
        match model {
            FineTrimKind::Roll { left, right } => Self::Roll {
                left: Wire::write(left),
                right: Wire::write(right),
            },
            FineTrimKind::Slip { clip } => Self::Slip {
                clip: Wire::write(clip),
            },
            FineTrimKind::Slide { clip } => Self::Slide {
                clip: Wire::write(clip),
            },
        }
    }
}

/// Как участвует в точной подрезке один клип.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrimMember {
    pub clip: ClipRef,
    pub part: TrimPart,
}

mirror! {
    /// Что у клипа двигается.
    enum TrimPart = FineTrimPart {
        Edge(edge: ClipEdge),
        /// Клип целиком.
        Whole,
        /// Материал внутри него.
        Content,
    }
}

impl Wire for TrimMember {
    type Model = (ClipId, FineTrimPart);

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok((
            field!(around, self.clip, "clip"),
            field!(around, self.part, "part"),
        ))
    }

    fn write((clip, part): &Self::Model) -> Self {
        Self {
            clip: Wire::write(clip),
            part: Wire::write(part),
        }
    }
}

/// Точная подрезка с участниками. Не названы — их подберёт документ: соседи и связанные с ними.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlannedTrim {
    pub what: FineTrim,
    /// Участвуют ли связанные клипы, когда участников подбирает документ.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub links: LinkPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<TrimMember>>,
}

impl Wire for PlannedTrim {
    type Model = ModelTrim;

    fn read(self, around: &Around<'_>) -> Result<ModelTrim, Fault> {
        let what = field!(around, self.what, "what");
        match field!(around, self.members, "members") {
            Some(members) => Ok(ModelTrim::restored(what, members)),
            None => around
                .project
                .plan_fine_trim(what, self.links.read(around)?)
                .map_err(|error| crate::refusals::fault_of_clip(error).inside("what")),
        }
    }

    fn write(model: &ModelTrim) -> Self {
        Self {
            what: FineTrim::write(&model.kind()),
            links: LinkPolicy::default(),
            members: Some(model.parts().iter().map(TrimMember::write).collect()),
        }
    }
}
