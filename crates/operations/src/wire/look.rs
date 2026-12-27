//! Вид клипа: место в кадре, размер, подрезка, громкость, смешение и правка картинки.
use super::{
    Around, Wire,
    amounts::{Degrees, FramePoint, Percent, Pixels},
    field,
    keys::style_named,
    knobs::describe_limits,
    mirror,
};
use crate::{fault::Fault, reasons};
use document::model::{
    blend::BlendMode as ModelBlend,
    clip_style::{ClipStyle, StyleEdit},
    keyframe::StyleParameter,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

/// Как цвет клипа смешивается с тем, что под ним.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlendMode(pub String);

impl Wire for BlendMode {
    type Model = ModelBlend;

    fn read(self, _: &Around<'_>) -> Result<ModelBlend, Fault> {
        ModelBlend::from_key(&self.0).ok_or_else(|| {
            let allowed: Vec<_> = ModelBlend::all().map(ModelBlend::key).collect();
            let fault = Fault::new(reasons::VALUE_UNKNOWN_NAME).with("got", self.0);
            fault.with("allowed", allowed)
        })
    }

    fn write(model: &ModelBlend) -> Self {
        Self(model.key().to_owned())
    }
}

impl JsonSchema for BlendMode {
    fn schema_name() -> Cow<'static, str> {
        "BlendMode".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let names: Vec<_> = ModelBlend::all().map(ModelBlend::key).collect();
        json_schema!({
            "description": "Как цвет клипа смешивается с тем, что под ним.",
            "type": "string", "enum": names,
        })
    }
}

mirror! {
    /// Во сколько раз больше станет кадр исходника.
    #[derive(Copy, Default)]
    enum DetailSize = document::model::detail::DetailSize {
        /// Размер прежний, картинка чётче.
        Same,
        #[default]
        Double,
        Quadruple,
    }
}

mirror! {
    /// Скорость против правдивости.
    #[derive(Copy, Default)]
    enum DetailQuality = document::model::detail::DetailQuality {
        #[default]
        Fast,
        Best,
    }
}

mirror! {
    /// Какие детали прибавить материалу.
    struct DetailCare = document::model::detail::DetailCare {
        /// Сколько от улучшенной картинки взять, в процентах. Ноль — ничего не прибавлять.
        #[schemars(range(max = 100), extend("x-unit" = "percent"))]
        strength: u8,
        #[serde(default)]
        size: DetailSize,
        #[serde(default)]
        quality: DetailQuality,
    }
}

/// Дописывает числам вида пределы их ручек.
fn with_limits(schema: &mut Schema) {
    let fields = schema.get_mut("properties").and_then(Value::as_object_mut);
    for (name, field) in fields.into_iter().flatten() {
        let knob = style_named(name).map(|parameter| parameter.described().knob());
        if let (Some(knob), Ok(field)) = (knob, <&mut Schema>::try_from(field)) {
            describe_limits(field, knob);
        }
    }
}

/// Вид клипа: место в кадре, размер, подрезка, громкость и смешение. Названо только то, что меняют или что у нового
/// клипа не как обычно.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(transform = with_limits)]
pub struct Look {
    /// Место середины клипа от середины кадра: вправо.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_x: Option<Pixels<f64>>,
    /// Вниз.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_y: Option<Pixels<f64>>,
    /// Размер; пока пропорции закрыты — по обеим сторонам.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<Percent<f64>>,
    /// Размер по высоте. Действует, только когда пропорции открыты.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<Percent<f64>>,
    /// По часовой стрелке.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<Degrees<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opacity: Option<Percent<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_left: Option<Percent<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_right: Option<Percent<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_top: Option<Percent<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_bottom: Option<Percent<f64>>,
    /// Громкость клипа: 100 — как записано.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<Percent<f64>>,
    /// Точка, вокруг которой клип растёт и вертится, от его середины.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot: Option<FramePoint>,
    /// Анимируется ли место двумя ручками вместо пути. Если на месте уже есть ключи, их вместе с ним переводит
    /// `clip.set_place_axes`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separate_axes: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uniform_scale: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blend: Option<BlendMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<bool>,
    /// Сколько шума убрать, в процентах.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(max = 100), extend("x-unit" = "percent"))]
    pub denoise: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<DetailCare>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_reframe: Option<bool>,
}

/// Правки вида, которые названы в `look`, в порядке документа.
fn edits_of(look: Look, around: &Around<'_>) -> Result<Vec<StyleEdit>, Fault> {
    let mut edits = Vec::new();
    edits.extend(look.uniform_scale.map(StyleEdit::UniformScale));
    edits.extend(look.separate_axes.map(StyleEdit::SeparateAxes));
    let mut number = |parameter: StyleParameter, value: Option<Result<f64, Fault>>| {
        let value = value.transpose();
        let value = value.map_err(|fault| fault.inside(parameter.described().key()))?;
        edits.extend(value.map(|value| StyleEdit::Number(parameter, value)));
        Ok::<_, Fault>(())
    };
    use StyleParameter as P;
    number(
        P::PositionX,
        look.position_x.map(|value| value.read(around)),
    )?;
    number(
        P::PositionY,
        look.position_y.map(|value| value.read(around)),
    )?;
    number(P::Scale, look.scale.map(|value| value.read(around)))?;
    number(P::ScaleY, look.scale_y.map(|value| value.read(around)))?;
    number(P::Rotation, look.rotation.map(|value| value.read(around)))?;
    number(P::Opacity, look.opacity.map(|value| value.read(around)))?;
    number(P::CropLeft, look.crop_left.map(|value| value.read(around)))?;
    number(
        P::CropRight,
        look.crop_right.map(|value| value.read(around)),
    )?;
    number(P::CropTop, look.crop_top.map(|value| value.read(around)))?;
    number(
        P::CropBottom,
        look.crop_bottom.map(|value| value.read(around)),
    )?;
    number(P::Volume, look.volume.map(|value| value.read(around)))?;
    edits.extend(field!(around, look.pivot, "pivot").map(StyleEdit::Pivot));
    edits.extend(field!(around, look.blend, "blend").map(StyleEdit::Blend));
    edits.extend(look.stabilize.map(StyleEdit::Stabilize));
    edits.extend(look.denoise.map(StyleEdit::Denoise));
    edits.extend(field!(around, look.detail, "detail").map(StyleEdit::Detail));
    edits.extend(look.auto_reframe.map(StyleEdit::AutoReframe));
    Ok(edits)
}

/// Записывает названные правки. Из двух правок одного свойства действует последняя — она и останется.
pub(crate) fn look_of(edits: &[StyleEdit]) -> Look {
    let mut look = Look::default();
    for edit in edits {
        match *edit {
            StyleEdit::Number(parameter, value) => match parameter {
                StyleParameter::PositionX => look.position_x = Some(Pixels(value)),
                StyleParameter::PositionY => look.position_y = Some(Pixels(value)),
                StyleParameter::Scale => look.scale = Some(Percent(value)),
                StyleParameter::ScaleY => look.scale_y = Some(Percent(value)),
                StyleParameter::Rotation => look.rotation = Some(Degrees(value)),
                StyleParameter::Opacity => look.opacity = Some(Percent(value)),
                StyleParameter::CropLeft => look.crop_left = Some(Percent(value)),
                StyleParameter::CropRight => look.crop_right = Some(Percent(value)),
                StyleParameter::CropTop => look.crop_top = Some(Percent(value)),
                StyleParameter::CropBottom => look.crop_bottom = Some(Percent(value)),
                StyleParameter::Volume => look.volume = Some(Percent(value)),
            },
            StyleEdit::Pivot(place) => look.pivot = Some(FramePoint::write(&place)),
            StyleEdit::SeparateAxes(is_apart) => look.separate_axes = Some(is_apart),
            StyleEdit::UniformScale(is_uniform) => look.uniform_scale = Some(is_uniform),
            StyleEdit::Blend(mode) => look.blend = Some(BlendMode::write(&mode)),
            StyleEdit::Stabilize(is_on) => look.stabilize = Some(is_on),
            StyleEdit::Denoise(percent) => look.denoise = Some(percent),
            StyleEdit::Detail(care) => look.detail = Some(DetailCare::write(&care)),
            StyleEdit::AutoReframe(is_on) => look.auto_reframe = Some(is_on),
        }
    }
    look
}

/// Правки отдельных свойств вида: остальные остаются такими, какими их застанет команда.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LookEdits(pub Look);

impl Wire for LookEdits {
    type Model = Vec<StyleEdit>;

    fn read(self, around: &Around<'_>) -> Result<Vec<StyleEdit>, Fault> {
        edits_of(self.0, around)
    }

    fn write(model: &Vec<StyleEdit>) -> Self {
        Self(look_of(model))
    }
}

/// Вид целиком: неназванное — как у нового клипа.
impl Wire for Look {
    type Model = ClipStyle;

    fn read(self, around: &Around<'_>) -> Result<ClipStyle, Fault> {
        let edits = edits_of(self, around)?;
        ClipStyle::default()
            .with_edits(&edits)
            .map_err(crate::refusals::fault_of_keyframe)
    }

    fn write(model: &ClipStyle) -> Self {
        look_of(&model.edits_since(&ClipStyle::default()))
    }
}
