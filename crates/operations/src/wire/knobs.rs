//! Значения ручек. Число, флаг и имя варианта пишутся как есть, остальное — объектом с названием вида.
use super::{
    Around, Wire,
    amounts::{ClipPoints, OfKnob, Share},
    field,
    ids::Key,
};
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
    Number(OfKnob),
    /// Имя варианта списка.
    Choice(Key),
    Rich(RichValue),
}

/// Значения из нескольких чисел. Цвет — какой виден на экране: красный, зелёный, синий от нуля до единицы и
/// непрозрачность.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RichValue {
    Color([Share; 4]),
    /// Два, три или четыре числа.
    Vector(#[schemars(length(min = 2, max = 4))] Vec<OfKnob>),
    /// Точки кривой слева направо: вход и выход.
    Curve(Vec<[OfKnob; 2]>),
    /// Кривая по кругу оттенков: правый край продолжается левым.
    AroundCurve(Vec<[OfKnob; 2]>),
    Gradient(Vec<ColorStop>),
    Grid(GridValue),
    Form(Form),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorStop {
    /// Место от нуля до единицы.
    pub at: Share,
    pub color: [Share; 4],
}

/// Сетка сдвигов: узлы строками сверху вниз.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GridValue {
    /// Столбцы и строки.
    pub size: [usize; 2],
    /// Сдвиг узла в долях сторон.
    pub shifts: Vec<[Share; 2]>,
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
        share: Share,
    },
}

/// Точка пути. Усы отсчитываются от неё самой.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormPoint {
    pub at: [ClipPoints; 2],
    #[serde(default, skip_serializing_if = "super::is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub before: [ClipPoints; 2],
    #[serde(default, skip_serializing_if = "super::is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub after: [ClipPoints; 2],
}

impl Wire for FormPoint {
    type Model = ModelPoint;

    fn read(self, around: &Around<'_>) -> Result<ModelPoint, Fault> {
        Ok(ModelPoint {
            at: field!(around, self.at, "at"),
            before: field!(around, self.before, "before"),
            after: field!(around, self.after, "after"),
        })
    }

    fn write(model: &ModelPoint) -> Self {
        let ModelPoint { at, before, after } = model;
        Self {
            at: Wire::write(at),
            before: Wire::write(before),
            after: Wire::write(after),
        }
    }
}

impl Form {
    /// Поле, в котором это значение лежит на проводе.
    const fn field(&self) -> &'static str {
        match self {
            Self::Named(_) => "named",
            Self::Drawn(_) => "drawn",
            Self::Between { .. } => "between",
        }
    }

    fn form(self, around: &Around<'_>) -> Result<ModelForm, Fault> {
        Ok(match self {
            Self::Named(name) => ModelForm::Named(name.read(around)?),
            Self::Drawn(points) => ModelForm::Drawn(points.read(around)?.into()),
            Self::Between { from, to, share } => ModelForm::Between(Arc::new(Passage {
                from: *field!(around, from, "from"),
                to: *field!(around, to, "to"),
                share: field!(around, share, "share"),
            })),
        })
    }
}

impl Wire for Form {
    type Model = ModelForm;

    fn read(self, around: &Around<'_>) -> Result<ModelForm, Fault> {
        let field = self.field();
        self.form(around).map_err(|fault| fault.inside(field))
    }

    fn write(model: &ModelForm) -> Self {
        match model {
            ModelForm::Named(name) => Self::Named(Key::write(name)),
            ModelForm::Drawn(points) => Self::Drawn(points.iter().map(FormPoint::write).collect()),
            ModelForm::Between(passage) => Self::Between {
                from: Box::new(Self::write(&passage.from)),
                to: Box::new(Self::write(&passage.to)),
                share: Share(passage.share),
            },
        }
    }
}

impl RichValue {
    /// Поле, в котором это значение лежит на проводе.
    const fn field(&self) -> &'static str {
        match self {
            Self::Color(_) => "color",
            Self::Vector(_) => "vector",
            Self::Curve(_) => "curve",
            Self::AroundCurve(_) => "around_curve",
            Self::Gradient(_) => "gradient",
            Self::Grid(_) => "grid",
            Self::Form(_) => "form",
        }
    }

    fn read(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        let field = self.field();
        self.value(around).map_err(|fault| fault.inside(field))
    }

    fn value(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        let curve = |points, ends| {
            let curve = Curve::with_ends(points, ends).map(ModelValue::Curve);
            curve.ok_or_else(|| Fault::unreadable("curve"))
        };
        Ok(match self {
            Self::Color(color) => ModelValue::Color(color.read(around)?),
            Self::Vector(parts) => match *parts.read(around)?.as_slice() {
                [x, y] => ModelValue::Vector2([x, y]),
                [x, y, z] => ModelValue::Vector3([x, y, z]),
                [x, y, z, w] => ModelValue::Vector4([x, y, z, w]),
                _ => return Err(Fault::unreadable("vector")),
            },
            Self::Curve(points) => curve(points.read(around)?, CurveEnds::Open)?,
            Self::AroundCurve(points) => curve(points.read(around)?, CurveEnds::Joined)?,
            Self::Gradient(stops) => {
                let gradient = Gradient::new(stops.read(around)?);
                ModelValue::Gradient(gradient.ok_or_else(|| Fault::unreadable("gradient"))?)
            }
            Self::Grid(grid) => {
                let grid = Grid::new(grid.size, field!(around, grid.shifts, "shifts"));
                ModelValue::Grid(grid.ok_or_else(|| Fault::unreadable("grid"))?)
            }
            Self::Form(form) => ModelValue::Form(form.read(around)?),
        })
    }
}

impl Wire for ColorStop {
    type Model = GradientStop;

    fn read(self, around: &Around<'_>) -> Result<GradientStop, Fault> {
        Ok(GradientStop {
            at: field!(around, self.at, "at"),
            color: field!(around, self.color, "color"),
        })
    }

    fn write(model: &GradientStop) -> Self {
        Self {
            at: Share(model.at),
            color: model.color.map(Share),
        }
    }
}

impl Wire for KnobValue {
    type Model = ModelValue;

    fn read(self, around: &Around<'_>) -> Result<ModelValue, Fault> {
        Ok(match self {
            Self::Flag(flag) => ModelValue::Flag(flag),
            Self::Number(number) => ModelValue::Number(number.read(around)?),
            Self::Choice(name) => ModelValue::Choice(name.read(around)?),
            Self::Rich(value) => value.read(around)?,
        })
    }

    fn write(model: &ModelValue) -> Self {
        let rich = match model {
            ModelValue::Number(number) => return Self::Number(OfKnob(*number)),
            ModelValue::Flag(flag) => return Self::Flag(*flag),
            ModelValue::Choice(name) => return Self::Choice(Key::write(name)),
            ModelValue::Color(color) => RichValue::Color(color.map(Share)),
            ModelValue::Vector2(parts) => RichValue::Vector(parts.map(OfKnob).to_vec()),
            ModelValue::Vector3(parts) => RichValue::Vector(parts.map(OfKnob).to_vec()),
            ModelValue::Vector4(parts) => RichValue::Vector(parts.map(OfKnob).to_vec()),
            ModelValue::Curve(curve) => {
                let points = Wire::write(&curve.points().to_vec());
                match curve.ends() {
                    CurveEnds::Open => RichValue::Curve(points),
                    CurveEnds::Joined => RichValue::AroundCurve(points),
                }
            }
            ModelValue::Gradient(gradient) => {
                RichValue::Gradient(gradient.stops().iter().map(ColorStop::write).collect())
            }
            ModelValue::Grid(grid) => RichValue::Grid(GridValue {
                size: grid.size(),
                shifts: Wire::write(&grid.shifts().to_vec()),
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
        "x-refusals": [reasons::KNOB_UNKNOWN],
    })
}

/// Названные ручки и их значения. Неназванные остаются как были.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(extend("x-knobs" = true))]
#[schemars(extend("x-refusals" = ["knob.unknown", "knob.value_wrong"]))]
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

/// Постоянные значения всех этих ручек.
pub(crate) fn values_of(
    knobs: &[Knob],
    constant: impl Fn(Id) -> Option<ModelValue>,
) -> ModelValues {
    let named = knobs
        .iter()
        .filter_map(|knob| Some((knob.id(), constant(knob.id())?)));
    named.collect()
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
