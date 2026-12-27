//! Как клип ведёт себя у краёв, в движении и под рукой оператора: затухания, смаз, голос, стабилизация.
use super::{
    Around, Wire,
    amounts::Percent,
    field,
    ids::ObjectRef,
    is_default, mirror,
    time::{EndLengths, Length},
};
use crate::fault::Fault;
use document::model::{
    motion_blur::ClipBlur as ModelBlur,
    project::{ClipEnds as ModelEnds, ClipFades as ModelFades, EndMarks},
    sound_care::VoiceCare as ModelCare,
    steadiness::Steadiness as ModelSteadiness,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Плавное нарастание и затухание звука.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fades {
    pub fade_in: Length,
    pub fade_out: Length,
}

impl Wire for Fades {
    type Model = ModelFades;

    fn read(self, around: &Around<'_>) -> Result<ModelFades, Fault> {
        let fade_in = field!(around, self.fade_in, "fade_in");
        let fade_out = field!(around, self.fade_out, "fade_out");
        Ok(ModelFades::new(fade_in, fade_out))
    }

    fn write(model: &ModelFades) -> Self {
        Self {
            fade_in: Wire::write(&model.fade_in()),
            fade_out: Wire::write(&model.fade_out()),
        }
    }
}

/// Что делать с ключами клипа, когда меняется его длина.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ClipEnds {
    /// Как принято в проекте у клипов этого вида.
    ByKind,
    /// Ключи остаются на своих кадрах.
    Loose,
    /// Держатся за края; где кончается появление и начинается уход, видно по самим ключам.
    Auto,
    /// Держатся за края; появление и уход столько и длятся.
    Placed(EndLengths),
}

impl Wire for ClipEnds {
    type Model = ModelEnds;

    fn read(self, around: &Around<'_>) -> Result<ModelEnds, Fault> {
        Ok(match self {
            Self::ByKind => ModelEnds::ByKind,
            Self::Loose => ModelEnds::Loose,
            Self::Auto => ModelEnds::Kept(EndMarks::Auto),
            Self::Placed(lengths) => {
                ModelEnds::Kept(EndMarks::Placed(field!(around, lengths, "placed")))
            }
        })
    }

    fn write(model: &ModelEnds) -> Self {
        match model {
            ModelEnds::ByKind => Self::ByKind,
            ModelEnds::Loose => Self::Loose,
            ModelEnds::Kept(EndMarks::Auto) => Self::Auto,
            ModelEnds::Kept(EndMarks::Placed(lengths)) => Self::Placed(Wire::write(lengths)),
        }
    }
}

/// Угол затвора: 360 — затвор открыт весь кадр, 180 — половину.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ShutterAngle(pub u16);

impl Wire for ShutterAngle {
    type Model = document::model::motion_blur::ShutterAngle;

    fn read(self, _: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok(Self::Model::new(self.0))
    }

    fn write(model: &Self::Model) -> Self {
        Self(model.degrees())
    }
}

impl JsonSchema for ShutterAngle {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "ShutterAngle".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let limits = document::model::motion_blur::ShutterAngle::LIMITS;
        json_schema!({
            "type": "integer", "x-unit": "degrees", "minimum": 0,
            "x-minimum": limits.start(), "x-maximum": limits.end(),
        })
    }
}

mirror! {
    /// Смазан ли клип, когда движется по кадру.
    enum ClipBlur = ModelBlur {
        /// Как принято в проекте.
        ByProject,
        Off,
        /// Свой угол затвора.
        Own(angle: ShutterAngle),
    }
}

/// Забота о голосе клипа.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VoiceCare {
    /// Насколько ровным сделать голос.
    pub evenness: Percent,
    /// Насколько убрать шум.
    pub cleaning: Percent,
}

impl Wire for VoiceCare {
    type Model = ModelCare;

    fn read(self, around: &Around<'_>) -> Result<ModelCare, Fault> {
        Ok(ModelCare::default()
            .with_evenness(field!(around, self.evenness, "evenness"))
            .with_cleaning(field!(around, self.cleaning, "cleaning")))
    }

    fn write(model: &ModelCare) -> Self {
        Self {
            evenness: Percent(model.evenness()),
            cleaning: Percent(model.cleaning()),
        }
    }
}

mirror! {
    /// Как должна вести себя камера.
    enum SteadyMode = document::model::steadiness::SteadyMode {
        /// Едет плавно.
        Smooth,
        /// Стоит как на штативе.
        Tripod,
        /// Держит на месте отслеженный предмет.
        Object(object: ObjectRef),
    }
}

mirror! {
    /// Чем закрыть края, которые открывает поправка.
    #[derive(Copy, Default)]
    enum EdgeCover = document::model::steadiness::EdgeCover {
        /// Тем, что камера сняла там чуть раньше или позже, а чего не сняла — приближением.
        #[default]
        Neighbors,
        /// Только приближением.
        Zoom,
    }
}

/// Как убирать тряску камеры.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Steadiness {
    pub mode: SteadyMode,
    pub strength: Percent,
    /// Самое большое приближение, которое поправка вправе сделать.
    pub most_zoom: Percent,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub edges: EdgeCover,
}

impl Wire for Steadiness {
    type Model = ModelSteadiness;

    fn read(self, around: &Around<'_>) -> Result<ModelSteadiness, Fault> {
        Ok(ModelSteadiness::default()
            .with_mode(field!(around, self.mode, "mode"))
            .with_strength(field!(around, self.strength, "strength"))
            .with_most_zoom(field!(around, self.most_zoom, "most_zoom"))
            .with_edges(self.edges.read(around)?))
    }

    fn write(model: &ModelSteadiness) -> Self {
        Self {
            mode: SteadyMode::write(&model.mode()),
            strength: Percent(model.strength()),
            most_zoom: Percent(model.most_zoom()),
            edges: EdgeCover::write(&model.edges()),
        }
    }
}
