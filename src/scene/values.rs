//! Значения сценария в значения ручек. Отказ всегда говорит, что подошло бы: исправлять его будет тот, кто
//! окна редактора не видит.
use super::steps::Options;
use crate::model::{
    keyframe::{Curve, CurveHandle, Easing, EasingPreset},
    time::Time,
};
use property::{Form, Gradient, GradientStop, Id, Knob, KnobKind, KnobValue};
use serde_json::Value;

/// Что понимает любой клип: время, место и вид.
pub(super) const PLACING: [&str; 7] = [
    "start", "length", "at", "pivot", "scale", "rotation", "opacity",
];

/// Почему шаг не сделан.
pub(super) type Refusal = String;

/// `value` как значение ручки `knob`.
pub(super) fn knob_value(knob: &Knob, value: &Value) -> Result<KnobValue, Refusal> {
    let read = match knob.kind() {
        KnobKind::Number(_) => number(value).map(KnobValue::Number),
        KnobKind::Flag { .. } => value.as_bool().map(KnobValue::Flag),
        KnobKind::Choice(_) => value.as_str().and_then(Id::new).map(KnobValue::Choice),
        KnobKind::Color(_) => color(value).map(KnobValue::Color),
        KnobKind::Vector(_) => numbers(value).and_then(|parts| knob.default().with_vector(&parts)),
        KnobKind::Gradient(_) => gradient(value).map(KnobValue::Gradient),
        KnobKind::Form(_) => value
            .as_str()
            .and_then(Id::new)
            .map(|kind| KnobValue::Form(Form::Named(kind))),
        // Кривых и сеток у фигур и титров нет.
        _ => None,
    };
    let accepted = read.and_then(|read| knob.accepted(&read));
    accepted.ok_or_else(|| {
        let name = knob.id().as_str();
        format!("`{name}` does not take {value}, it needs {}", wanted(knob))
    })
}

fn wanted(knob: &Knob) -> String {
    match knob.kind() {
        KnobKind::Number(_) => "a number".into(),
        KnobKind::Flag { .. } => "true or false".into(),
        KnobKind::Choice(choice) => list(choice.options().iter().map(|option| option.id.as_str())),
        KnobKind::Color(_) => "a color like \"#ff7a3d\"".into(),
        KnobKind::Vector(_) => "a list of numbers like [0, 0]".into(),
        KnobKind::Gradient(_) => "a list of colors like [\"#ff7a3d\", \"#ff4d8d\"]".into(),
        KnobKind::Form(_) => "a kind of shape".into(),
        _ => "a value a script cannot give".into(),
    }
}

/// «one of a, b, c» — чтобы опечатка исправлялась с первого раза.
pub(super) fn list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    format!("one of {}", names.collect::<Vec<_>>().join(", "))
}

pub(super) fn number(value: &Value) -> Option<f32> {
    value.as_f64().map(|number| number as f32)
}

pub(super) fn numbers(value: &Value) -> Option<Vec<f32>> {
    value.as_array()?.iter().map(number).collect()
}

/// `#rgb`, `#rrggbb` или `#rrggbbaa`.
pub(super) fn color(value: &Value) -> Option<[f32; 4]> {
    let digits = value.as_str()?.strip_prefix('#')?;
    let digits: Vec<u8> = digits
        .chars()
        .map(|digit| digit.to_digit(16).map(|digit| digit as u8))
        .collect::<Option<_>>()?;
    let parts: Vec<u8> = match digits.len() {
        3 => digits.iter().map(|digit| digit * 17).collect(),
        6 | 8 => digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair[1])
            .collect(),
        _ => return None,
    };
    let part = |index: usize| {
        parts
            .get(index)
            .map_or(1.0, |part| f32::from(*part) / 255.0)
    };
    Some([part(0), part(1), part(2), part(3)])
}

/// Цвета через равные доли или пары «место, цвет».
fn gradient(value: &Value) -> Option<Gradient> {
    let stops = value.as_array()?;
    let last = stops.len().saturating_sub(1).max(1) as f32;
    let stops = stops.iter().enumerate().map(|(index, stop)| {
        let (at, ink) = match stop.as_array().map(Vec::as_slice) {
            Some([at, ink]) => (number(at)?, ink),
            _ => (index as f32 / last, stop),
        };
        Some(GradientStop {
            at,
            color: color(ink)?,
        })
    });
    Gradient::new(stops.collect::<Option<_>>()?)
}

pub(super) fn seconds(value: f64) -> Result<Time, Refusal> {
    let is_sound = value.is_finite() && value >= 0.0;
    is_sound
        .then(|| Time::try_from_secs_f64(value).ok())
        .flatten()
        .ok_or_else(|| format!("{value} is not a time in seconds"))
}

const EASINGS: [(&str, EasingPreset); 5] = [
    ("linear", EasingPreset::Linear),
    ("smooth", EasingPreset::SmoothBoth),
    ("smooth_start", EasingPreset::SmoothStart),
    ("smooth_finish", EasingPreset::SmoothFinish),
    ("hold", EasingPreset::Hold),
];

/// Имя плавности или четыре числа, как у `cubic-bezier` на сайтах.
pub(super) fn easing(value: &Value) -> Result<Easing, Refusal> {
    let named = value.as_str().and_then(|name| {
        let mut known = EASINGS.iter();
        known.find(|(known, _)| *known == name)
    });
    if let Some((_, preset)) = named {
        return Ok(preset.easing());
    }
    let drawn = numbers(value).and_then(|parts| match parts.as_slice() {
        [x1, y1, x2, y2] => Some(Easing::Curve(Curve {
            start: CurveHandle::new(*x1, *y1)?,
            finish: CurveHandle::new(*x2, *y2)?,
        })),
        _ => None,
    });
    drawn.ok_or_else(|| {
        let names = list(EASINGS.iter().map(|(name, _)| *name));
        format!("the easing {value} is unknown, use {names} or [x1, y1, x2, y2]")
    })
}

/// Ищет по имени среди `all`; имя — подпись в окне строчными буквами через подчёркивание.
pub(super) fn named<T: Copy>(
    all: &[T],
    label: impl Fn(T) -> &'static str,
    name: &str,
    what: &str,
) -> Result<T, Refusal> {
    let key = |item: T| label(item).to_lowercase().replace(' ', "_");
    let mut known = all.iter().copied();
    known.find(|item| key(*item) == name).ok_or_else(|| {
        let names: Vec<_> = all.iter().map(|item| key(*item)).collect();
        let names = list(names.iter().map(String::as_str));
        format!("there is no {what} \"{name}\", use {names}")
    })
}

/// Ручки, которые разбирают по одной: лишнее имя — ошибка, а не тишина.
pub(super) struct Taking {
    left: Options,
}

impl Taking {
    pub(super) const fn new(options: Options) -> Self {
        Self { left: options }
    }

    pub(super) fn take(&mut self, name: &str) -> Option<Value> {
        self.left.remove(name)
    }

    pub(super) fn number(&mut self, name: &str) -> Result<Option<f32>, Refusal> {
        self.read(name, "a number", number)
    }

    pub(super) fn time(&mut self, name: &str) -> Result<Option<Time>, Refusal> {
        let read = self.read(name, "a time in seconds", Value::as_f64)?;
        read.map(seconds).transpose()
    }

    pub(super) fn word(&mut self, name: &str) -> Result<Option<String>, Refusal> {
        self.read(name, "a word", |value| value.as_str().map(str::to_owned))
    }

    pub(super) fn point(&mut self, name: &str) -> Result<Option<[f32; 2]>, Refusal> {
        self.read(name, "a pair of numbers like [0, 0]", |value| {
            numbers(value)?.try_into().ok()
        })
    }

    pub(super) fn read<T>(
        &mut self,
        name: &str,
        wanted: &str,
        read: impl Fn(&Value) -> Option<T>,
    ) -> Result<Option<T>, Refusal> {
        let Some(value) = self.take(name) else {
            return Ok(None);
        };
        let read = read(&value);
        let refusal = || format!("`{name}` does not take {value}, it needs {wanted}");
        read.map(Some).ok_or_else(refusal)
    }

    pub(super) fn rest(self) -> impl Iterator<Item = (String, Value)> {
        self.left.into_iter()
    }

    /// Всё ли разобрали. `known` — что ещё можно было написать.
    pub(super) fn finish(self, known: &[&str]) -> Result<(), Refusal> {
        match self.left.keys().next() {
            None => Ok(()),
            Some(name) => Err(unknown(name, known.iter().copied())),
        }
    }
}

pub(super) fn unknown<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Refusal {
    format!("there is no `{name}` here, use {}", list(known))
}
