//! Значения ручек эффектов в файле проекта.
//!
//! Вид значения узнаётся по самой записи, а не по описанию эффекта: файл читается и там, где
//! этого эффекта нет, и его ручки доживают до возвращения.
use super::error::LoadError;
use effect_catalog::KnobValues;
use property::{
    Curve, CurveEnds, Form, FormPoint, Gradient, GradientStop, Grid, Id, KnobValue, Passage,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub type KnobValuesFile = BTreeMap<String, KnobValueFile>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KnobValueFile {
    Flag(bool),
    /// Целое пишется без точки: такие файлы понимают и прежние версии.
    Whole(i32),
    Number(f32),
    Choice(String),
    Color {
        color: [f32; 4],
    },
    Vector2 {
        vector: [f32; 2],
    },
    Vector3 {
        vector: [f32; 3],
    },
    Vector4 {
        vector: [f32; 4],
    },
    Curve {
        curve: Vec<[f32; 2]>,
    },
    /// Кривая по кругу оттенков: правый край продолжается левым.
    AroundCurve {
        around: Vec<[f32; 2]>,
    },
    Gradient {
        gradient: Vec<StopFile>,
    },
    Grid {
        grid: GridFile,
    },
    Form {
        form: FormFile,
    },
}

/// Форма фигуры: вид, путь или место между двумя формами.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FormFile {
    Named(String),
    /// Точка — место и два уса от неё.
    Drawn(Vec<[f32; 6]>),
    Between {
        from: Box<Self>,
        to: Box<Self>,
        share: f32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StopFile {
    at: f32,
    color: [f32; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridFile {
    /// Столбцы и строки.
    size: [usize; 2],
    shifts: Vec<[f32; 2]>,
}

pub(super) fn knob_value_file(value: &KnobValue) -> KnobValueFile {
    /// До этого числа целые помещаются в дробное без потерь.
    const EXACT: f32 = 16_777_216.0;
    match value {
        KnobValue::Number(number) if number.fract() == 0.0 && number.abs() <= EXACT => {
            KnobValueFile::Whole(*number as i32)
        }
        KnobValue::Number(number) => KnobValueFile::Number(*number),
        KnobValue::Flag(flag) => KnobValueFile::Flag(*flag),
        KnobValue::Choice(id) => KnobValueFile::Choice(id.as_str().to_owned()),
        KnobValue::Color(color) => KnobValueFile::Color { color: *color },
        KnobValue::Vector2(vector) => KnobValueFile::Vector2 { vector: *vector },
        KnobValue::Vector3(vector) => KnobValueFile::Vector3 { vector: *vector },
        KnobValue::Vector4(vector) => KnobValueFile::Vector4 { vector: *vector },
        KnobValue::Curve(curve) => {
            let points = curve.points().to_vec();
            match curve.ends() {
                CurveEnds::Open => KnobValueFile::Curve { curve: points },
                CurveEnds::Joined => KnobValueFile::AroundCurve { around: points },
            }
        }
        KnobValue::Gradient(gradient) => {
            let stops = gradient.stops().iter();
            let stops = stops.map(|GradientStop { at, color }| StopFile {
                at: *at,
                color: *color,
            });
            KnobValueFile::Gradient {
                gradient: stops.collect(),
            }
        }
        KnobValue::Grid(grid) => KnobValueFile::Grid {
            grid: GridFile {
                size: grid.size(),
                shifts: grid.shifts().to_vec(),
            },
        },
        KnobValue::Form(form) => KnobValueFile::Form {
            form: form_file(form),
        },
    }
}

fn form_file(form: &Form) -> FormFile {
    match form {
        Form::Named(name) => FormFile::Named(name.as_str().to_owned()),
        Form::Drawn(points) => {
            let points = points.iter().map(|point| {
                let ([x, y], [bx, by], [ax, ay]) = (point.at, point.before, point.after);
                [x, y, bx, by, ax, ay]
            });
            FormFile::Drawn(points.collect())
        }
        Form::Between(passage) => FormFile::Between {
            from: Box::new(form_file(&passage.from)),
            to: Box::new(form_file(&passage.to)),
            share: passage.share,
        },
    }
}

fn form_of(file: &FormFile) -> Result<Form, LoadError> {
    Ok(match file {
        FormFile::Named(name) => Form::Named(knob_id_of(name)?),
        FormFile::Drawn(points) => {
            let points = points.iter().map(|[x, y, bx, by, ax, ay]| FormPoint {
                at: [*x, *y],
                before: [*bx, *by],
                after: [*ax, *ay],
            });
            Form::Drawn(points.collect())
        }
        FormFile::Between { from, to, share } => Form::Between(Arc::new(Passage {
            from: form_of(from)?,
            to: form_of(to)?,
            share: *share,
        })),
    })
}

pub(super) fn knob_value_of(file: &KnobValueFile) -> Result<KnobValue, LoadError> {
    let broken = || LoadError::BrokenKnob {
        name: format!("{file:?}"),
    };
    let value = match file {
        KnobValueFile::Flag(flag) => KnobValue::Flag(*flag),
        KnobValueFile::Whole(number) => KnobValue::Number(*number as f32),
        KnobValueFile::Number(number) => KnobValue::Number(*number),
        KnobValueFile::Choice(name) => KnobValue::Choice(knob_id_of(name)?),
        KnobValueFile::Color { color } => KnobValue::Color(*color),
        KnobValueFile::Vector2 { vector } => KnobValue::Vector2(*vector),
        KnobValueFile::Vector3 { vector } => KnobValue::Vector3(*vector),
        KnobValueFile::Vector4 { vector } => KnobValue::Vector4(*vector),
        KnobValueFile::Curve { curve } => {
            KnobValue::Curve(Curve::new(curve.clone()).ok_or_else(broken)?)
        }
        KnobValueFile::AroundCurve { around } => {
            let curve = Curve::with_ends(around.clone(), CurveEnds::Joined);
            KnobValue::Curve(curve.ok_or_else(broken)?)
        }
        KnobValueFile::Gradient { gradient } => {
            let stops = gradient.iter().map(|StopFile { at, color }| GradientStop {
                at: *at,
                color: *color,
            });
            KnobValue::Gradient(Gradient::new(stops.collect()).ok_or_else(broken)?)
        }
        KnobValueFile::Grid { grid } => {
            let shifts = grid.shifts.clone();
            KnobValue::Grid(Grid::new(grid.size, shifts).ok_or_else(broken)?)
        }
        KnobValueFile::Form { form } => KnobValue::Form(form_of(form)?),
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err(broken())
    }
}

pub(super) fn knob_id_of(name: &str) -> Result<Id, LoadError> {
    Id::new(name).ok_or_else(|| LoadError::BrokenKnob {
        name: name.to_owned(),
    })
}

pub(crate) fn knob_values_file(values: &KnobValues) -> KnobValuesFile {
    let entries = values.iter();
    entries
        .map(|(id, value)| (id.as_str().to_owned(), knob_value_file(value)))
        .collect()
}

pub(crate) fn knob_values_of(file: &KnobValuesFile) -> Result<KnobValues, LoadError> {
    let entries = file.iter();
    entries
        .map(|(name, value)| Ok((knob_id_of(name)?, knob_value_of(value)?)))
        .collect()
}
