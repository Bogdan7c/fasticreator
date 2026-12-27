//! Значения ручек. Число, флаг и имя варианта пишутся как есть, остальное — объектом с названием вида.
use super::{Around, Wire, amounts::Plain, ids::Key};
use crate::{fault::Fault, reasons};
use effect_catalog::KnobValues as ModelValues;
use property::{
    Curve, CurveEnds, Form as ModelForm, FormPoint as ModelPoint, Gradient, GradientStop, Grid, Id,
    Knob, KnobKind, KnobValue as ModelValue, Passage, Unit,
};
use schemars::{JsonSchema, Schema, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, sync::Arc};

/// Значение одной ручки. Какой вид ей нужен и в каких пределах, говорит её описание в чтении и в списке ручек.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum KnobValue {
    Flag(bool),
    Number(f32),
    /// Имя варианта списка.
    Choice(Key),
    Rich(RichValue),
}

/// Значения из нескольких чисел. Цвет — какой виден на экране: красный, зелёный, синий от нуля до единицы и
/// непрозрачность.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RichValue {
    Color([f32; 4]),
    /// Два, три или четыре числа.
    Vector(Vec<f32>),
    /// Точки кривой слева направо: вход и выход.
    Curve(Vec<[f32; 2]>),
    /// Кривая по кругу оттенков: правый край продолжается левым.
    AroundCurve(Vec<[f32; 2]>),
    Gradient(Vec<ColorStop>),
    Grid(GridValue),
    Form(Form),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    /// Место от нуля до единицы.
    pub at: f32,
    pub color: [f32; 4],
}

/// Сетка сдвигов: узлы строками сверху вниз.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GridValue {
    /// Столбцы и строки.
    pub size: [usize; 2],
    /// Сдвиг узла в долях сторон.
    pub shifts: Vec<[f32; 2]>,
}

/// Форма фигуры: вид по имени, путь пера или место на полпути между двумя формами.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Form {
    Named(Key),
    Drawn(Vec<FormPoint>),
    Between {
        from: Box<Self>,
        to: Box<Self>,
        /// Пройденная доля. Пружина уводит её за единицу.
        share: f32,
    },
}

/// Точка пути. Усы отсчитываются от неё самой.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormPoint {
    pub at: [f32; 2],
    #[serde(default, skip_serializing_if = "super::is_default")]
    pub before: [f32; 2],
    #[serde(default, skip_serializing_if = "super::is_default")]
    pub after: [f32; 2],
}

impl Wire for FormPoint {
    type Model = ModelPoint;

    fn read(self, _: &Around<'_>) -> Result<ModelPoint, Fault> {
        let Self { at, before, after } = self;
        Ok(ModelPoint { at, before, after })
    }

    fn write(model: &ModelPoint) -> Self {
        let ModelPoint { at, before, after } = *model;
        Self { at, before, after }
    }
}

impl Wire for Form {
    type Model = ModelForm;

    fn read(self, around: &Around<'_>) -> Result<ModelForm, Fault> {
        Ok(match self {
            Self::Named(name) => ModelForm::Named(name.read(around)?),
            Self::Drawn(points) => ModelForm::Drawn(points.read(around)?.into()),
            Self::Between { from, to, share } => ModelForm::Between(Arc::new(Passage {
                from: *from.read(around)?,
                to: *to.read(around)?,
                share,
            })),
        })
    }

    fn write(model: &ModelForm) -> Self {
        match model {
            ModelForm::Named(name) => Self::Named(Key::write(name)),
            ModelForm::Drawn(points) => Self::Drawn(points.iter().map(FormPoint::write).collect()),
            ModelForm::Between(passage) => Self::Between {
                from: Box::new(Self::write(&passage.from)),
                to: Box::new(Self::write(&passage.to)),
                share: passage.share,
            },
        }
    }
}

impl RichValue {
    fn read(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        let curve = |points, ends| {
            let curve = Curve::with_ends(points, ends).map(ModelValue::Curve);
            curve.ok_or_else(|| Fault::unreadable("curve"))
        };
        Ok(match self {
            Self::Color(color) => ModelValue::Color(color),
            Self::Vector(parts) => match *parts.as_slice() {
                [x, y] => ModelValue::Vector2([x, y]),
                [x, y, z] => ModelValue::Vector3([x, y, z]),
                [x, y, z, w] => ModelValue::Vector4([x, y, z, w]),
                _ => return Err(Fault::unreadable("vector")),
            },
            Self::Curve(points) => curve(points, CurveEnds::Open)?,
            Self::AroundCurve(points) => curve(points, CurveEnds::Joined)?,
            Self::Gradient(stops) => {
                let stops = stops.into_iter().map(|stop| GradientStop {
                    at: stop.at,
                    color: stop.color,
                });
                let gradient = Gradient::new(stops.collect());
                ModelValue::Gradient(gradient.ok_or_else(|| Fault::unreadable("gradient"))?)
            }
            Self::Grid(grid) => {
                let grid = Grid::new(grid.size, grid.shifts);
                ModelValue::Grid(grid.ok_or_else(|| Fault::unreadable("grid"))?)
            }
            Self::Form(form) => ModelValue::Form(form.read(around)?),
        })
    }
}

impl Wire for KnobValue {
    type Model = ModelValue;

    fn read(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        let value = match self {
            Self::Flag(flag) => ModelValue::Flag(flag),
            Self::Number(number) => ModelValue::Number(number),
            Self::Choice(name) => ModelValue::Choice(name.read(around)?),
            Self::Rich(value) => value.read(around)?,
        };
        if value.is_finite() {
            Ok(value)
        } else {
            Plain(f32::INFINITY).read(around).map(ModelValue::Number)
        }
    }

    fn write(model: &ModelValue) -> Self {
        let rich = match model {
            ModelValue::Number(number) => return Self::Number(*number),
            ModelValue::Flag(flag) => return Self::Flag(*flag),
            ModelValue::Choice(name) => return Self::Choice(Key::write(name)),
            ModelValue::Color(color) => RichValue::Color(*color),
            ModelValue::Vector2(parts) => RichValue::Vector(parts.to_vec()),
            ModelValue::Vector3(parts) => RichValue::Vector(parts.to_vec()),
            ModelValue::Vector4(parts) => RichValue::Vector(parts.to_vec()),
            ModelValue::Curve(curve) => {
                let points = curve.points().to_vec();
                match curve.ends() {
                    CurveEnds::Open => RichValue::Curve(points),
                    CurveEnds::Joined => RichValue::AroundCurve(points),
                }
            }
            ModelValue::Gradient(gradient) => {
                let stops = gradient.stops().iter().map(|stop| ColorStop {
                    at: stop.at,
                    color: stop.color,
                });
                RichValue::Gradient(stops.collect())
            }
            ModelValue::Grid(grid) => RichValue::Grid(GridValue {
                size: grid.size(),
                shifts: grid.shifts().to_vec(),
            }),
            ModelValue::Form(form) => RichValue::Form(Form::write(form)),
        };
        Self::Rich(rich)
    }
}

/// Единица числа тем же словом, что в пометке `x-unit`.
pub(crate) const fn unit_word(unit: Unit) -> Option<&'static str> {
    match unit {
        Unit::Plain => None,
        Unit::Percent => Some("percent"),
        Unit::Pixels => Some("project_pixels"),
        Unit::Degrees => Some("degrees"),
        Unit::Seconds => Some("seconds"),
        Unit::Decibels => Some("decibels"),
        Unit::Hertz => Some("hertz"),
        Unit::Ratio => Some("ratio"),
    }
}

/// Пределы числовой ручки в схеме. Число за пределом — не отказ: ручка встаёт на край, поэтому это не `minimum`.
pub(crate) fn describe_limits(schema: &mut Schema, knob: &Knob) {
    if let KnobKind::Number(number) = knob.kind() {
        schema.insert("x-minimum".to_owned(), number.limits().least.into());
        schema.insert("x-maximum".to_owned(), number.limits().most.into());
    }
}

/// Схема таблицы, в которой ручки известны заранее: у каждой имя, единица и пределы.
pub(crate) fn schema_of_numbers<'a>(
    about: &str,
    knobs: impl Iterator<Item = (&'static str, &'a Knob)>,
) -> Schema {
    let fields = knobs.map(|(name, knob)| {
        let mut field = json_schema!({ "type": "number" });
        if let KnobKind::Number(number) = knob.kind()
            && let Some(unit) = unit_word(number.unit())
        {
            field.insert("x-unit".to_owned(), unit.into());
        }
        describe_limits(&mut field, knob);
        (name.to_owned(), Value::from(field))
    });
    json_schema!({
        "description": about,
        "type": "object",
        "properties": fields.collect::<Map<_, _>>(),
        "additionalProperties": false,
    })
}

/// Названные ручки и их значения. Неназванные остаются как были.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(extend("x-knobs" = true))]
pub struct KnobValues(pub BTreeMap<Key, KnobValue>);

impl KnobValues {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Wire for KnobValues {
    type Model = ModelValues;

    fn read(self, around: &Around<'_>) -> Result<ModelValues, Fault> {
        let read = |(name, value): (Key, KnobValue)| {
            let place = name.0.clone();
            let entry = name
                .read(around)
                .and_then(|id| Ok((id, value.read(around)?)));
            entry.map_err(|fault| fault.inside(&place))
        };
        self.0.into_iter().map(read).collect()
    }

    fn write(model: &ModelValues) -> Self {
        let entries = model.iter();
        Self(
            entries
                .map(|(id, value)| (Key::write(id), KnobValue::write(value)))
                .collect(),
        )
    }
}

/// Сверяет значения с описаниями ручек. Документ чужую ручку молча пропустил бы, а клиент не узнал бы об опечатке.
pub(crate) fn check_values<'a>(
    values: &ModelValues,
    described: impl Fn(Id) -> Option<&'a Knob>,
) -> Result<(), Fault> {
    for (name, value) in values {
        let wrong = |reason| Fault::new(reason).inside(name.as_str()).inside("values");
        let knob = described(*name).ok_or_else(|| wrong(reasons::KNOB_UNKNOWN))?;
        if knob.accepted(value).is_none() {
            return Err(wrong(reasons::KNOB_VALUE_WRONG));
        }
    }
    Ok(())
}
