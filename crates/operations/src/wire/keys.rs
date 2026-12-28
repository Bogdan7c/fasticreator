//! Ручки, ключи, плавность и путь клипа по кадру.
use super::{
    Around, Wire,
    amounts::FramePoint,
    field,
    ids::{ClipRef, EffectRef, Key, MaskRef},
    is_default,
    knobs::KnobValue,
    mirror,
    time::{ClipMoment, Length, is_zero, zero},
};
use crate::{fault::Fault, reasons};
use document::model::{
    keyframe::{
        Curve, CurveHandle, Easing as ModelEasing, EasingPreset, Keyframe, KeyframeParameter,
        KeyframeTrack, PathPoint, Repeat as ModelRepeat, Spring, StyleParameter, TimeShift,
    },
    lead::KnobAddress as ModelAddress,
    mask::MaskParameter,
    project::{HandCare as ModelCare, KnobTake as ModelTake, PathEdit as ModelPathEdit},
    text::TextParameter,
    time::Time,
};
use property::{Id, KnobValue as ModelValue};
use protocol::RefusalCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Ручка клипа. Ручка вида зовётся своим именем: «opacity», «position»; ручка части клипа — вместе с частью:
/// «text.size», «shape.width», «physics.bounce». Ручку эффекта и маски называют объектом: у клипа их бывает много.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(extend("x-knob" = true))]
#[schemars(extend("x-refusals" = ["knob.unknown"]))]
pub enum KnobRef {
    Own(KnobName),
    Effect { effect: EffectRef, knob: Key },
    Mask { mask: MaskRef, knob: Key },
}

/// Имя ручки самого клипа.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KnobName(pub String);

impl JsonSchema for KnobName {
    fn schema_name() -> Cow<'static, str> {
        "KnobName".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Ручка клипа: «opacity», «position» или ручка его части — «text.size», «physics.bounce».",
            "type": "string",
            "pattern": r"^([a-z]+\.)?[a-z][a-z0-9_-]*$",
        })
    }
}

/// Место клипа одной ручкой: её ключи — точки пути.
pub(crate) const POSITION: &str = "position";

/// Части клипа, у которых есть свои ручки. Так же части названы в списке изменённых свойств.
pub(crate) mod part {
    pub const TEXT: &str = "text";
    pub const SHAPE: &str = "shape";
    pub const PAINT: &str = "paint";
    pub const PINS: &str = "pins";
    pub const COPIES: &str = "copies";
    pub const PARTICLES: &str = "particles";
    pub const PHYSICS: &str = "physics";
    pub const OUTSIDE: &str = "outside";
    pub const INSTRUMENT: &str = "instrument";
}

pub(crate) fn style_named(name: &str) -> Option<StyleParameter> {
    let mut all = StyleParameter::ALL.into_iter();
    all.find(|parameter| parameter.described().key() == name)
}

fn own_knob(name: &str) -> Option<KeyframeParameter> {
    let Some((part, knob)) = name.split_once('.') else {
        return if name == POSITION {
            Some(KeyframeParameter::Position)
        } else {
            style_named(name).map(KeyframeParameter::Style)
        };
    };
    if part == part::TEXT {
        return TextParameter::from_key(knob).map(KeyframeParameter::Text);
    }
    let id = Id::new(knob)?;
    Some(match part {
        part::SHAPE => KeyframeParameter::Shape(id),
        part::PAINT => KeyframeParameter::Paint(id),
        part::PINS => KeyframeParameter::Pin(id),
        part::COPIES => KeyframeParameter::Copies(id),
        part::PARTICLES => KeyframeParameter::Simulation(id),
        part::PHYSICS => KeyframeParameter::Physics(id),
        part::OUTSIDE => KeyframeParameter::Outside(id),
        part::INSTRUMENT => KeyframeParameter::Instrument(id),
        _ => return None,
    })
}

/// Имя ручки, если она принадлежит самому клипу. `None` — ручка эффекта или маски.
pub(crate) fn own_name(parameter: KeyframeParameter) -> Option<String> {
    let inside = |part: &str, id: &str| Some(format!("{part}.{id}"));
    match parameter {
        KeyframeParameter::Position => Some(POSITION.to_owned()),
        KeyframeParameter::Style(style) => Some(style.described().key().to_owned()),
        KeyframeParameter::Text(text) => inside(part::TEXT, text.key()),
        KeyframeParameter::Shape(id) => inside(part::SHAPE, id.as_str()),
        KeyframeParameter::Paint(id) => inside(part::PAINT, id.as_str()),
        KeyframeParameter::Pin(id) => inside(part::PINS, id.as_str()),
        KeyframeParameter::Copies(id) => inside(part::COPIES, id.as_str()),
        KeyframeParameter::Simulation(id) => inside(part::PARTICLES, id.as_str()),
        KeyframeParameter::Physics(id) => inside(part::PHYSICS, id.as_str()),
        KeyframeParameter::Outside(id) => inside(part::OUTSIDE, id.as_str()),
        KeyframeParameter::Instrument(id) => inside(part::INSTRUMENT, id.as_str()),
        KeyframeParameter::Effect { .. } | KeyframeParameter::Mask { .. } => None,
    }
}

impl Wire for KnobRef {
    type Model = KeyframeParameter;

    fn read(self, around: &Around<'_>) -> Result<KeyframeParameter, Fault> {
        let unknown = |name: &str| Fault::new(reasons::KNOB_UNKNOWN).with("got", name);
        match self {
            Self::Own(KnobName(name)) => own_knob(&name).ok_or_else(|| unknown(&name)),
            Self::Effect { effect, knob } => Ok(KeyframeParameter::Effect {
                effect: field!(around, effect, "effect"),
                key: field!(around, knob, "knob"),
            }),
            Self::Mask { mask, knob } => {
                let parameter = MaskParameter::from_key(&knob.0);
                Ok(KeyframeParameter::Mask {
                    mask: field!(around, mask, "mask"),
                    parameter: parameter.ok_or_else(|| unknown(&knob.0).inside("knob"))?,
                })
            }
        }
    }

    fn write(model: &KeyframeParameter) -> Self {
        match model {
            KeyframeParameter::Effect { effect, key } => Self::Effect {
                effect: EffectRef::write(effect),
                knob: Key::write(key),
            },
            KeyframeParameter::Mask { mask, parameter } => Self::Mask {
                mask: MaskRef::write(mask),
                knob: Key(parameter.key().to_owned()),
            },
            // Остальные ручки принадлежат клипу, и имя у них есть всегда.
            own => Self::Own(KnobName(own_name(*own).unwrap_or_default())),
        }
    }
}

mirror! {
    /// Ручка любого клипа.
    struct KnobAddress = ModelAddress {
        clip: ClipRef,
        knob: KnobRef,
    }
}

/// Готовые виды плавности.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EasingName {
    /// С одной скоростью.
    Linear,
    SmoothStart,
    SmoothFinish,
    SmoothBoth,
    /// Стоит до следующего ключа, затем меняется скачком.
    Hold,
}

/// Как значение идёт от ключа к следующему: готовый вид или своя кривая.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Easing {
    Named(EasingName),
    Shaped(EasingShape),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EasingShape {
    /// Две точки кривой, у каждой доля времени и доля пути.
    Curve([[f32; 2]; 2]),
    /// Перелетает цель, качается и успокаивается.
    Spring {
        /// Отскок от нуля до единицы.
        bounce: f32,
        /// Какая часть хода досталась отрезку: у целой пружины — от нуля до единицы.
        #[serde(default = "whole", skip_serializing_if = "is_whole")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        part: [f32; 2],
    },
}

const fn whole() -> [f32; 2] {
    [0.0, 1.0]
}

fn is_whole(part: &[f32; 2]) -> bool {
    *part == whole()
}

impl Default for Easing {
    fn default() -> Self {
        Self::Named(EasingName::Linear)
    }
}

impl Wire for Easing {
    type Model = ModelEasing;

    fn read(self, _: &Around<'_>) -> Result<ModelEasing, Fault> {
        let broken = || Fault::unreadable("easing");
        Ok(match self {
            Self::Named(name) => match name {
                EasingName::Linear => EasingPreset::Linear,
                EasingName::SmoothStart => EasingPreset::SmoothStart,
                EasingName::SmoothFinish => EasingPreset::SmoothFinish,
                EasingName::SmoothBoth => EasingPreset::SmoothBoth,
                EasingName::Hold => EasingPreset::Hold,
            }
            .easing(),
            Self::Shaped(EasingShape::Curve([start, finish])) => {
                let handle = |[time, value]: [f32; 2]| CurveHandle::new(time, value);
                ModelEasing::Curve(Curve {
                    start: handle(start).ok_or_else(broken)?,
                    finish: handle(finish).ok_or_else(broken)?,
                })
            }
            Self::Shaped(EasingShape::Spring { bounce, part }) => {
                let spring = Spring::piece(bounce, part[0], part[1]);
                ModelEasing::Spring(spring.ok_or_else(broken)?)
            }
        })
    }

    fn write(model: &ModelEasing) -> Self {
        if let Some(preset) = model.preset() {
            return Self::Named(match preset {
                EasingPreset::Linear => EasingName::Linear,
                EasingPreset::SmoothStart => EasingName::SmoothStart,
                EasingPreset::SmoothFinish => EasingName::SmoothFinish,
                EasingPreset::SmoothBoth => EasingName::SmoothBoth,
                EasingPreset::Hold => EasingName::Hold,
            });
        }
        let pair = |handle: CurveHandle| [handle.time(), handle.value()];
        match model {
            ModelEasing::Hold => Self::Named(EasingName::Hold),
            ModelEasing::Curve(curve) => {
                Self::Shaped(EasingShape::Curve([pair(curve.start), pair(curve.finish)]))
            }
            ModelEasing::Spring(spring) => Self::Shaped(EasingShape::Spring {
                bounce: spring.bounce(),
                part: spring.part().into(),
            }),
        }
    }
}

mirror! {
    /// Как повторять ключи после последнего.
    enum RepeatWay = document::model::keyframe::RepeatWay {
        /// С первого ключа.
        Again,
        /// Туда и обратно.
        BackAndForth,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub way: RepeatWay,
    /// Ключи раньше этого времени играются один раз.
    #[serde(default = "zero::<ClipMoment>", skip_serializing_if = "is_zero")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub from: ClipMoment,
}

impl Wire for Repeat {
    type Model = ModelRepeat;

    fn read(self, around: &Around<'_>) -> Result<ModelRepeat, Fault> {
        Ok(ModelRepeat {
            way: field!(around, self.way, "way"),
            from: field!(around, self.from, "from"),
        })
    }

    fn write(model: &ModelRepeat) -> Self {
        Self {
            way: RepeatWay::write(&model.way),
            from: Wire::write(&model.from),
        }
    }
}

/// Ключ ручки. Время — от начала клипа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "KeyOf{V}")]
pub struct KeyOf<V> {
    pub at: ClipMoment,
    pub value: V,
    /// Ход к следующему ключу.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub easing: Easing,
}

pub type KnobKey = KeyOf<KnobValue>;
pub type PathKey = KeyOf<PathStop>;

/// Точка пути: место в кадре и то, как через него идёт линия.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathStop {
    pub place: FramePoint,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub bend: StopBend,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StopBend {
    /// Плавно: усы ставятся сами по соседним точкам.
    #[default]
    Smooth,
    /// Углом.
    Corner,
    /// Усы поставлены рукой; отсчитываются от самой точки.
    Free {
        arriving: FramePoint,
        leaving: FramePoint,
    },
}

impl Wire for PathStop {
    type Model = PathPoint;

    fn read(self, around: &Around<'_>) -> Result<PathPoint, Fault> {
        use document::model::keyframe::Bend;
        let place = field!(around, self.place, "place");
        Ok(match self.bend {
            StopBend::Smooth => PathPoint::new(place, Bend::Smooth),
            StopBend::Corner => PathPoint::new(place, Bend::Corner),
            StopBend::Free { arriving, leaving } => {
                let inside = |fault: Fault, side| fault.inside(side).inside("free").inside("bend");
                let arriving = arriving.read(around);
                let arriving = arriving.map_err(|fault| inside(fault, "arriving"))?;
                let leaving = leaving.read(around);
                let leaving = leaving.map_err(|fault| inside(fault, "leaving"))?;
                PathPoint::free(place, arriving, leaving)
            }
        })
    }

    fn write(model: &PathPoint) -> Self {
        use document::model::keyframe::{Bend, Whisker};
        let whisker = |side| FramePoint::write(&model.whisker(side));
        Self {
            place: FramePoint::write(&model.place()),
            bend: match model.bend() {
                Bend::Smooth => StopBend::Smooth,
                Bend::Corner => StopBend::Corner,
                Bend::Free => StopBend::Free {
                    arriving: whisker(Whisker::Arriving),
                    leaving: whisker(Whisker::Leaving),
                },
            },
        }
    }
}

impl<V: Wire> Wire for KeyOf<V> {
    type Model = Keyframe<V::Model>;

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        let at: Time = field!(around, self.at, "at");
        if at.is_negative() {
            return Err(crate::refusals::before_start().inside("at"));
        }
        if let Some(length) = around.key_limit().filter(|length| at > *length) {
            let late = Fault::with_code(RefusalCode::OutOfRange, reasons::KEY_OUTSIDE_CLIP);
            return Err(late
                .with("clip_length", Length::write(&length).0)
                .inside("at"));
        }
        Ok(Keyframe {
            at,
            value: field!(around, self.value, "value"),
            easing: field!(around, self.easing, "easing"),
        })
    }

    fn write(model: &Self::Model) -> Self {
        Self {
            at: Wire::write(&model.at),
            value: V::write(&model.value),
            easing: Easing::write(&model.easing),
        }
    }
}

/// Дорожка ключей вместе с повтором.
/// `place` — поле, в котором лежат ключи.
pub(super) fn track_of<V>(
    place: &str,
    keys: Vec<KeyOf<V>>,
    repeat: Option<Repeat>,
    around: &Around<'_>,
) -> Result<KeyframeTrack<V::Model>, Fault>
where
    V: Wire,
    V::Model: document::model::keyframe::KeyValue,
{
    let inside = |fault: Fault| fault.inside(place);
    let keys = keys.read(around).map_err(inside)?;
    let repeat = field!(around, repeat, "repeat");
    let track = KeyframeTrack::from_keys(keys);
    let track = track.map_err(|error| inside(crate::refusals::fault_of_keyframe(error)))?;
    Ok(track.repeating(repeat))
}

mirror! {
    /// Как путь пройдёт через точку.
    enum Bend = document::model::keyframe::Bend {
        /// Плавно: усы ставятся сами по соседним точкам.
        Smooth,
        /// Углом.
        Corner,
        /// Усы поставлены рукой.
        Free,
    }
}

mirror! {
    /// Один из двух усов точки.
    enum Whisker = document::model::keyframe::Whisker {
        /// Со стороны предыдущей точки.
        Arriving,
        /// В сторону следующей.
        Leaving,
    }
}

mirror! {
    /// Идёт ли второй ус за тем, который тянут.
    enum OtherWhisker = document::model::keyframe::OtherWhisker {
        /// Остаётся на одной прямой, если стоял на ней.
        Follows,
        Stays,
    }
}

mirror! {
    /// Место клипа: одна ручка или две.
    enum PlaceAxes = document::model::project::PlaceAxes {
        Together,
        Apart,
    }
}

mirror! {
    /// Что сделать с путём клипа. Время — от начала клипа.
    enum PathEdit = ModelPathEdit {
        /// Поставить ключ на саму линию, не меняя её.
        Mark { at: ClipMoment },
        /// Согнуть путь в ключе иначе.
        Bend { at: ClipMoment, bend: Bend },
        /// Вести ус ключа.
        Pull {
            at: ClipMoment,
            side: Whisker,
            /// Конец уса, считая от ключа.
            tip: FramePoint,
            other: OtherWhisker,
        },
        /// Сдвинуть весь путь.
        Shift { by: FramePoint },
        /// Сделать скорость одинаковой по всему пути. Форма не меняется.
        EvenOut,
    }
}

/// Ключ, который двигают: ручка и его время от начала клипа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyPlace {
    pub knob: KnobRef,
    pub at: ClipMoment,
}

impl Wire for KeyPlace {
    type Model = (KeyframeParameter, Time);

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok((
            field!(around, self.knob, "knob"),
            field!(around, self.at, "at"),
        ))
    }

    fn write((knob, at): &Self::Model) -> Self {
        Self {
            knob: KnobRef::write(knob),
            at: Wire::write(at),
        }
    }
}

/// Что показывала ручка в этот момент.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub at: ClipMoment,
    pub value: KnobValue,
}

impl Wire for Sample {
    type Model = (Time, ModelValue);

    fn read(self, around: &Around<'_>) -> Result<Self::Model, Fault> {
        Ok((
            field!(around, self.at, "at"),
            field!(around, self.value, "value"),
        ))
    }

    fn write((at, value): &Self::Model) -> Self {
        Self {
            at: Wire::write(at),
            value: KnobValue::write(value),
        }
    }
}

/// Движение одной ручки, снятое рукой. Времена — от начала клипа, по порядку.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnobTake {
    pub knob: KnobRef,
    pub samples: Vec<Sample>,
}

impl Wire for KnobTake {
    type Model = ModelTake;

    fn read(self, around: &Around<'_>) -> Result<ModelTake, Fault> {
        Ok(ModelTake {
            parameter: field!(around, self.knob, "knob"),
            samples: field!(around, self.samples, "samples"),
        })
    }

    fn write(model: &ModelTake) -> Self {
        let ModelTake { parameter, samples } = model;
        Self {
            knob: KnobRef::write(parameter),
            samples: Wire::write(samples),
        }
    }
}

/// Как из движения руки получаются ключи.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HandCare {
    /// На сколько времени в обе стороны сглаживается дрожь. Ноль — как есть.
    pub smoothing: Length,
    /// Насколько ключам можно отойти от руки: доля хода ползунка, а у места — высоты кадра.
    pub looseness: super::amounts::Share,
}

impl Wire for HandCare {
    type Model = ModelCare;

    fn read(self, around: &Around<'_>) -> Result<ModelCare, Fault> {
        Ok(ModelCare {
            smoothing: field!(around, self.smoothing, "smoothing"),
            looseness: field!(around, self.looseness, "looseness"),
        })
    }

    fn write(model: &ModelCare) -> Self {
        let ModelCare {
            smoothing,
            looseness,
        } = model;
        Self {
            smoothing: Wire::write(smoothing),
            looseness: Wire::write(looseness),
        }
    }
}

/// На сколько сдвинуты ключи, если сдвига нет.
pub(super) fn no_shift() -> super::time::Shift {
    Wire::write(&TimeShift::default())
}
