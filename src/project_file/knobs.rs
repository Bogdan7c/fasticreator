//! Значения ручек эффектов в файле проекта.
//!
//! Вид значения узнаётся по самой записи, а не по описанию эффекта: файл читается и там, где
//! этого эффекта нет, и его ручки доживают до возвращения.
use super::error::LoadError;
use effect_catalog::{Id, KnobValue, KnobValues};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
}

impl KnobValueFile {
    /// Понимают ли запись версии, у которых все ручки были целыми числами.
    pub(super) const fn is_whole(&self) -> bool {
        matches!(self, Self::Whole(_))
    }

    /// Понимают ли запись ключа версии, где ключами были только числа.
    pub(super) const fn is_number(&self) -> bool {
        matches!(self, Self::Whole(_) | Self::Number(_))
    }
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
    }
}

pub(super) fn knob_value_of(file: &KnobValueFile) -> Result<KnobValue, LoadError> {
    let value = match file {
        KnobValueFile::Flag(flag) => KnobValue::Flag(*flag),
        KnobValueFile::Whole(number) => KnobValue::Number(*number as f32),
        KnobValueFile::Number(number) => KnobValue::Number(*number),
        KnobValueFile::Choice(name) => KnobValue::Choice(knob_id_of(name)?),
        KnobValueFile::Color { color } => KnobValue::Color(*color),
        KnobValueFile::Vector2 { vector } => KnobValue::Vector2(*vector),
        KnobValueFile::Vector3 { vector } => KnobValue::Vector3(*vector),
        KnobValueFile::Vector4 { vector } => KnobValue::Vector4(*vector),
    };
    if value.is_finite() {
        Ok(value)
    } else {
        Err(LoadError::BrokenKnob {
            name: format!("{file:?}"),
        })
    }
}

pub(super) fn knob_id_of(name: &str) -> Result<Id, LoadError> {
    Id::new(name).ok_or_else(|| LoadError::BrokenKnob {
        name: name.to_owned(),
    })
}

pub(super) fn knob_values_file(values: &KnobValues) -> KnobValuesFile {
    let entries = values.iter();
    entries
        .map(|(id, value)| (id.as_str().to_owned(), knob_value_file(value)))
        .collect()
}

pub(super) fn knob_values_of(file: &KnobValuesFile) -> Result<KnobValues, LoadError> {
    let entries = file.iter();
    entries
        .map(|(name, value)| Ok((knob_id_of(name)?, knob_value_of(value)?)))
        .collect()
}
