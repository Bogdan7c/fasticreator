//! Ручки из описания: какие поля уместны у каждого вида и согласны ли они между собой.
use super::{
    MAX_ABOUT, MAX_KNOBS, MAX_NAME, check_text,
    error::{DescriptionError, Place, Problem},
    fields::{
        AnimateField, CourseField, KnobFields, OptionFields, ScopeField, SpaceField, UnitField,
    },
    id_of, line_of, shapes, toning,
};
use crate::{
    Choice, ChoiceOption, ColorKnob, ColorSpace, Course, Curve, CurveAxis, CurveKnob, Id,
    Interpolation, Knob, KnobKind, KnobScope, KnobValue, NumberKnob, Opacity, Precision, Role,
    Span, Unit, VectorKnob, VectorRole, Visibility,
    knob::{MIX, PACE, field_of},
};
use std::collections::BTreeMap;
use toml::{Spanned, Value};

const MAX_OPTIONS: usize = 64;
/// Целые до этого предела дробное число одинарной точности хранит без потерь.
const LARGEST_WHOLE: f32 = 16_777_216.0;
/// Зёрен случайности столько, сколько удобно прочитать и вписать руками.
const SEEDS: Span = Span {
    least: 0.0,
    most: 999_999.0,
};
/// Место на картинке можно увести и за её край, но не дальше соседнего кадра.
const POINT_LIMITS: Span = Span {
    least: -1.0,
    most: 2.0,
};

/// Проверяет ручки по порядку: условие показа ссылается только на то, что уже прочитано.
pub(super) fn read(
    text: &str,
    role: Role,
    fields: Vec<Spanned<KnobFields>>,
) -> Result<Vec<Knob>, DescriptionError> {
    if fields.len() > MAX_KNOBS {
        let problem = Problem::TooMany { most: MAX_KNOBS };
        return Err(DescriptionError::new(Place::Field("knob"), problem));
    }
    let mut knobs: Vec<Knob> = Vec::with_capacity(fields.len());
    for spanned in fields {
        let line = line_of(text, spanned.span().start);
        let fields = spanned.into_inner();
        let place = Place::Knob {
            id: fields.id.clone(),
            line,
        };
        let knob =
            knob(fields, role, &knobs).map_err(|problem| DescriptionError::new(place, problem))?;
        knobs.push(knob);
    }
    Ok(knobs)
}

/// Ручка, которая есть у каждого перехода: рендер сам ведёт его по этой кривой.
pub(super) fn pace(id: Id) -> Knob {
    Knob {
        id,
        name: "Pace".to_owned(),
        about: "How the transition moves from start to end: a straight line is an even speed"
            .to_owned(),
        page: None,
        group: Some("Timing".to_owned()),
        kind: KnobKind::Curve(CurveKnob {
            default: Curve::even(),
            limits: Span {
                least: 0.0,
                most: 1.0,
            },
            axis: CurveAxis::Plain,
            graph: None,
            color: None,
        }),
        interpolation: Interpolation::Never,
        shown_when: Vec::new(),
        scope: None,
    }
}

/// Ручка, которая есть у каждого эффекта картинки: рендер сам смешивает его с картинкой до него.
pub(super) fn mix(id: Id) -> Knob {
    let whole = Span {
        least: 0.0,
        most: 100.0,
    };
    Knob {
        id,
        name: "Mix".to_owned(),
        about: "How much of the effect is visible over the original picture".to_owned(),
        page: None,
        group: None,
        kind: KnobKind::Number(NumberKnob {
            precision: Precision::Fractional,
            default: whole.most,
            slider: whole,
            limits: whole,
            step: 1.0,
            unit: Unit::Percent,
            course: Course::Steady,
            colors: None,
        }),
        interpolation: Interpolation::Smooth,
        shown_when: Vec::new(),
        scope: None,
    }
}

fn knob(mut fields: KnobFields, role: Role, above: &[Knob]) -> Result<Knob, Problem> {
    let id = id_of(&fields.id)?;
    if matches!(id.as_str(), MIX | PACE) {
        return Err(Problem::ReservedId(fields.id));
    }
    // В шейдере `a-b` и `a_b` — одно и то же поле.
    let field = field_of(id);
    if above.iter().any(|knob| knob.field() == field) {
        return Err(Problem::RepeatedId(fields.id));
    }
    check_text(&fields.name, MAX_NAME)?;
    check_text(&fields.about, MAX_ABOUT)?;
    let titles = [&fields.page, &fields.group, &fields.graph];
    for title in titles.into_iter().flatten() {
        check_text(title, MAX_NAME)?;
    }
    if fields.course.is_some() && role != Role::Cut {
        return Err(Problem::CourseWithoutCut);
    }
    let kind = kind(&mut fields)?;
    refuse_leftovers(&fields)?;
    let interpolation = interpolation(&kind, fields.animate)?;
    let shown_when = std::mem::take(&mut fields.show_when);
    Ok(Knob {
        id,
        name: fields.name,
        about: fields.about,
        page: fields.page,
        group: fields.group,
        kind,
        interpolation,
        shown_when: conditions(shown_when, above)?,
        scope: fields.scope.map(scope),
    })
}

/// Забирает из `fields` всё, что относится к виду ручки. Оставшееся к нему не относится.
fn kind(fields: &mut KnobFields) -> Result<KnobKind, Problem> {
    let vector =
        |fields: &mut KnobFields, length, role| vector(fields, length, role).map(KnobKind::Vector);
    match fields.kind.as_str() {
        "float" => number(fields, Precision::Fractional).map(KnobKind::Number),
        "integer" => number(fields, Precision::Whole).map(KnobKind::Number),
        "seed" => seed(fields).map(KnobKind::Number),
        "boolean" => match required(&mut fields.default, "default")? {
            Value::Boolean(default) => Ok(KnobKind::Flag { default }),
            _ => Err(expected("default", "true or false")),
        },
        "enum" => choice(fields).map(KnobKind::Choice),
        "color" => color(fields).map(KnobKind::Color),
        "point" => vector(fields, 2, VectorRole::Point),
        "vector2" => vector(fields, 2, VectorRole::Plain),
        "vector3" => vector(fields, 3, VectorRole::Plain),
        "vector4" => vector(fields, 4, VectorRole::Plain),
        "curve" => shapes::curve(fields).map(KnobKind::Curve),
        "gradient" => shapes::gradient(fields).map(KnobKind::Gradient),
        "grid" => shapes::grid(fields).map(KnobKind::Grid),
        "wheel" => toning::wheel(fields).map(KnobKind::Wheel),
        "tones" => toning::tones(fields).map(KnobKind::Tones),
        "range" => toning::range(fields).map(KnobKind::Range),
        "warper" => toning::warper(fields).map(KnobKind::Warper),
        "matrix" | "texture" => Err(Problem::PlannedType(fields.kind.clone())),
        _ => Err(Problem::UnknownType(fields.kind.clone())),
    }
}

pub(super) fn required<T>(field: &mut Option<T>, name: &'static str) -> Result<T, Problem> {
    field.take().ok_or(Problem::Missing { field: name })
}

pub(super) const fn expected(field: &'static str, expected: &'static str) -> Problem {
    Problem::Expected { field, expected }
}

fn refuse_leftovers(fields: &KnobFields) -> Result<(), Problem> {
    let leftovers = [
        ("default", fields.default.is_some()),
        ("slider", fields.slider.is_some()),
        ("limits", fields.limits.is_some()),
        ("step", fields.step.is_some()),
        ("unit", fields.unit.is_some()),
        ("options", fields.options.is_some()),
        ("space", fields.space.is_some()),
        ("opacity", fields.opacity.is_some()),
        ("size", fields.size.is_some()),
        ("course", fields.course.is_some()),
        ("colors", fields.colors.is_some()),
        ("axis", fields.axis.is_some()),
        ("graph", fields.graph.is_some()),
        ("color", fields.color.is_some()),
    ];
    match leftovers.iter().find(|(_, is_left)| *is_left) {
        Some((field, _)) => Err(Problem::Excess { field }),
        None => Ok(()),
    }
}

fn number(fields: &mut KnobFields, precision: Precision) -> Result<NumberKnob, Problem> {
    let slider = span(required(&mut fields.slider, "slider")?, "slider")?;
    let limits = fields.limits.take().map(|limits| span(limits, "limits"));
    let limits = limits.transpose()?.unwrap_or(slider);
    let default = single(&required(&mut fields.default, "default")?)
        .ok_or(expected("default", "a number"))?;
    let step = fields.step.take().map(|step| step as f32);
    let step = match precision {
        Precision::Fractional => step.unwrap_or_else(|| natural_step(slider)),
        Precision::Whole | Precision::Seed => step.unwrap_or(1.0),
    };
    if !(step.is_finite() && step > 0.0) {
        return Err(expected("step", "a positive number"));
    }
    if precision == Precision::Whole {
        let is_whole = |number: f32| number.fract() == 0.0 && number.abs() <= LARGEST_WHOLE;
        let parts = [
            ("default", [default, default]),
            ("slider", [slider.least, slider.most]),
            ("limits", [limits.least, limits.most]),
            ("step", [step, step]),
        ];
        for (field, numbers) in parts {
            if !numbers.into_iter().all(is_whole) {
                return Err(expected(field, "whole for an integer"));
            }
        }
    }
    if !limits.covers(slider) {
        return Err(Problem::SliderOutsideLimits);
    }
    if !slider.contains(default) {
        return Err(Problem::DefaultOutsideSlider);
    }
    let course = match fields.course.take() {
        None | Some(CourseField::Steady) => Course::Steady,
        Some(CourseField::Peak) if precision == Precision::Fractional => Course::Peak,
        Some(CourseField::Peak) => return Err(expected("course", "\"steady\" for an integer")),
    };
    if course == Course::Peak && !limits.contains(0.0) {
        return Err(expected(
            "limits",
            "wide enough to include 0 with `course = \"peak\"`",
        ));
    }
    let colors = fields.colors.take().map(|ends| slider_colors(&ends));
    Ok(NumberKnob {
        course,
        colors: colors.transpose()?,
        precision,
        default,
        slider,
        limits,
        step,
        unit: fields.unit.take().map_or(Unit::Plain, unit),
    })
}

/// Полупрозрачный ползунок ничего не подсказал бы.
fn slider_colors([left, right]: &[String; 2]) -> Result<[[f32; 4]; 2], Problem> {
    let solid = |text| hex_color(text).filter(|color| color[3] == 1.0);
    match (solid(left), solid(right)) {
        (Some(left), Some(right)) => Ok([left, right]),
        _ => Err(expected("colors", "two colors like \"#ff8800\"")),
    }
}

/// Шаг не крупнее сотой доли размаха и не крупнее единицы: 0,01 для 0…1 и 1 для 0…100.
fn natural_step(slider: Span) -> f32 {
    let hundredth = (slider.most - slider.least) / 100.0;
    10.0_f32.powf(hundredth.log10().floor().min(0.0))
}

/// Пределы у всех зёрен одни, описывать их незачем.
fn seed(fields: &mut KnobFields) -> Result<NumberKnob, Problem> {
    let default = match fields.default.take() {
        Some(value) => single(&value)
            .filter(|number| number.fract() == 0.0 && SEEDS.contains(*number))
            .ok_or(expected("default", "a whole number from 0 to 999999"))?,
        None => 0.0,
    };
    Ok(NumberKnob {
        course: Course::Steady,
        precision: Precision::Seed,
        default,
        slider: SEEDS,
        limits: SEEDS,
        step: 1.0,
        unit: Unit::Plain,
        colors: None,
    })
}

fn choice(fields: &mut KnobFields) -> Result<Choice, Problem> {
    let listed = required(&mut fields.options, "options")?;
    if listed.len() < 2 {
        return Err(expected("options", "a list of at least two"));
    }
    if listed.len() > MAX_OPTIONS {
        return Err(Problem::TooMany { most: MAX_OPTIONS });
    }
    let mut options: Vec<ChoiceOption> = Vec::with_capacity(listed.len());
    for OptionFields { id, name } in listed {
        check_text(&name, MAX_NAME)?;
        let known = id_of(&id)?;
        if options.iter().any(|option| option.id == known) {
            return Err(Problem::RepeatedId(id));
        }
        options.push(ChoiceOption { id: known, name });
    }
    let default = required(&mut fields.default, "default")?;
    let default = default
        .as_str()
        .and_then(|name| options.iter().find(|option| option.id.as_str() == name))
        .ok_or(Problem::DefaultNotAnOption)?
        .id;
    Ok(Choice { options, default })
}

fn color(fields: &mut KnobFields) -> Result<ColorKnob, Problem> {
    const HINT: &str = "a color like \"#ff8800\", or \"#ff880080\" with `opacity = true`";
    let (opacity, space) = colour_kind(fields)?;
    let default = required(&mut fields.default, "default")?;
    let default = default
        .as_str()
        .and_then(hex_color)
        .filter(|color| opacity == Opacity::Adjustable || color[3] == 1.0)
        .ok_or(expected("default", HINT))?;
    Ok(ColorKnob {
        default,
        opacity,
        space,
    })
}

/// Бывает ли цвет прозрачным и в каком виде его ждёт шейдер.
pub(super) fn colour_kind(fields: &mut KnobFields) -> Result<(Opacity, ColorSpace), Problem> {
    let opacity = match fields.opacity.take() {
        Some(true) => Opacity::Adjustable,
        Some(false) | None => Opacity::Solid,
    };
    let space = match required(&mut fields.space, "space")? {
        SpaceField::Light => ColorSpace::Light,
        SpaceField::Grade => ColorSpace::Grade,
        SpaceField::Screen => ColorSpace::Screen,
    };
    Ok((opacity, space))
}

/// `#rrggbb` или `#rrggbbaa`.
pub(super) fn hex_color(text: &str) -> Option<[f32; 4]> {
    let digits = text.strip_prefix('#')?;
    let is_hex = digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    if !is_hex || !matches!(digits.len(), 6 | 8) {
        return None;
    }
    let mut color = [1.0; 4];
    for (part, channel) in color.iter_mut().enumerate().take(digits.len() / 2) {
        let pair = digits.get(part * 2..part * 2 + 2)?;
        *channel = f32::from(u8::from_str_radix(pair, 16).ok()?) / 255.0;
    }
    Some(color)
}

fn vector(fields: &mut KnobFields, length: usize, role: VectorRole) -> Result<VectorKnob, Problem> {
    let limits = match (role, fields.limits.take()) {
        (_, Some(limits)) => span(limits, "limits")?,
        (VectorRole::Point, None) => POINT_LIMITS,
        (VectorRole::Plain, None) => return Err(Problem::Missing { field: "limits" }),
    };
    let default = numbers(&required(&mut fields.default, "default")?)
        .filter(|default| default.numbers().len() == length)
        .ok_or(expected("default", "a list of numbers, one per component"))?;
    if !default.numbers().iter().all(|part| limits.contains(*part)) {
        return Err(Problem::DefaultOutsideLimits);
    }
    Ok(VectorKnob {
        default,
        role,
        limits,
    })
}

fn interpolation(kind: &KnobKind, wanted: Option<AnimateField>) -> Result<Interpolation, Problem> {
    let can_be_smooth = match kind {
        KnobKind::Flag { .. } | KnobKind::Choice(_) => false,
        KnobKind::Number(number) => number.precision != Precision::Seed,
        KnobKind::Color(_)
        | KnobKind::Vector(_)
        | KnobKind::Curve(_)
        | KnobKind::Gradient(_)
        | KnobKind::Grid(_)
        | KnobKind::Wheel(_)
        | KnobKind::Tones(_)
        | KnobKind::Range(_)
        | KnobKind::Warper(_) => true,
    };
    match wanted {
        Some(AnimateField::Smooth) if !can_be_smooth => Err(Problem::CannotBeSmooth),
        None if can_be_smooth => Ok(Interpolation::Smooth),
        Some(AnimateField::Smooth) => Ok(Interpolation::Smooth),
        Some(AnimateField::Never) => Ok(Interpolation::Never),
        Some(AnimateField::Step) | None => Ok(Interpolation::Step),
    }
}

pub(super) fn conditions(
    fields: BTreeMap<String, Vec<Value>>,
    above: &[Knob],
) -> Result<Vec<Visibility>, Problem> {
    let condition = |(name, listed): (String, Vec<Value>)| {
        let Some(master) = above.iter().find(|knob| knob.id.as_str() == name) else {
            return Err(Problem::ConditionNotAbove(name));
        };
        if !matches!(master.kind, KnobKind::Flag { .. } | KnobKind::Choice(_)) {
            return Err(Problem::ConditionNotDiscrete(name));
        }
        let values: Option<Vec<_>> = listed
            .iter()
            .map(|value| discrete(value).and_then(|value| master.accepted(&value)))
            .collect();
        match values {
            Some(values) if !values.is_empty() => Ok(Visibility {
                knob: master.id,
                values,
            }),
            _ => Err(Problem::ConditionNeverHolds { knob: name }),
        }
    };
    fields.into_iter().map(condition).collect()
}

fn discrete(value: &Value) -> Option<KnobValue> {
    match value {
        Value::Boolean(flag) => Some(KnobValue::Flag(*flag)),
        Value::String(name) => crate::Id::new(name).map(KnobValue::Choice),
        _ => None,
    }
}

/// Два, три или четыре числа в квадратных скобках.
fn numbers(value: &Value) -> Option<KnobValue> {
    let parts: Vec<f32> = value
        .as_array()?
        .iter()
        .map(single)
        .collect::<Option<_>>()?;
    match parts[..] {
        [x, y] => Some(KnobValue::Vector2([x, y])),
        [x, y, z] => Some(KnobValue::Vector3([x, y, z])),
        [x, y, z, w] => Some(KnobValue::Vector4([x, y, z, w])),
        _ => None,
    }
}

/// Значение готовой ручки, записанное в файле. `None` — такого у неё не бывает.
pub(super) fn written_value(knob: &Knob, value: &Value) -> Option<KnobValue> {
    let value = match &knob.kind {
        KnobKind::Number(_) => single(value)?.into(),
        KnobKind::Flag { .. } | KnobKind::Choice(_) => discrete(value)?,
        KnobKind::Color(_) => KnobValue::Color(hex_color(value.as_str()?)?),
        KnobKind::Vector(_) | KnobKind::Wheel(_) | KnobKind::Tones(_) | KnobKind::Range(_) => {
            numbers(value)?
        }
        KnobKind::Curve(curve) => KnobValue::Curve(shapes::points(value, curve.axis())?),
        KnobKind::Gradient(_) => KnobValue::Gradient(shapes::stops(value)?),
        KnobKind::Grid(grid) => KnobValue::Grid(shapes::shifts(value, grid.size())?),
        KnobKind::Warper(warper) => KnobValue::Grid(shapes::shifts(value, warper.size())?),
    };
    // Молча подправленное значение скрыло бы ошибку автора.
    knob.accepted(&value).filter(|accepted| *accepted == value)
}

/// Число, записанное с точкой или без неё.
pub(super) fn single(value: &Value) -> Option<f32> {
    let number = match value {
        Value::Float(number) => *number as f32,
        Value::Integer(number) => *number as f32,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

pub(super) fn span([least, most]: [f64; 2], field: &'static str) -> Result<Span, Problem> {
    Span::new(least as f32, most as f32)
        .ok_or(expected(field, "two numbers, the smaller one first"))
}

const fn scope(field: ScopeField) -> KnobScope {
    match field {
        ScopeField::Waveform => KnobScope::Waveform,
        ScopeField::Parade => KnobScope::Parade,
        ScopeField::Vectorscope => KnobScope::Vectorscope,
    }
}

const fn unit(field: UnitField) -> Unit {
    match field {
        UnitField::Percent => Unit::Percent,
        UnitField::Pixels => Unit::Pixels,
        UnitField::Degrees => Unit::Degrees,
        UnitField::Seconds => Unit::Seconds,
        UnitField::Decibels => Unit::Decibels,
        UnitField::Hertz => Unit::Hertz,
        UnitField::Ratio => Unit::Ratio,
    }
}
