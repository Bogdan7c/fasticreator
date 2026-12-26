//! Чтение ручек из TOML.
//!
//! Описание пишет кто угодно, в том числе агент, поэтому всё непонятное — отказ с местом и
//! причиной, а не догадка: опечатка в имени поля иначе тихо превратилась бы в заводское значение.
mod error;
mod fields;
mod knobs;
mod shapes;
mod toning;

use crate::{Id, Knob};
pub use error::{KnobError, ListError, Problem};
pub use fields::KnobFields;
pub use knobs::{conditions, expected, read, single, written_value};
use serde::Deserialize;
use toml::Spanned;

/// Предел ручек в одном описании. Это защита от испорченного файла: у физики один список на все роли, и он длинный.
const MAX_KNOBS: usize = 128;
/// Предел названия и раздела: длиннее не поместится ни в плитку, ни в строку инспектора.
pub const MAX_NAME: usize = 48;
/// Предел пояснения: это подсказка, а не статья.
pub const MAX_ABOUT: usize = 400;

/// Что позволено ручкам этого описания.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnobRules<'a> {
    /// Имена ручек, которые программа добавляет сама.
    pub reserved: &'a [&'a str],
    /// Бывает ли у этих ручек ход вслед за переходом (`course`).
    pub may_follow_cut: bool,
    /// Значения уходят в шейдер, а формы он не понимает.
    pub is_for_shader: bool,
}

/// Файл, в котором нет ничего, кроме ручек.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KnobListFields {
    #[serde(rename = "knob")]
    knobs: Vec<Spanned<KnobFields>>,
}

/// Ручки из файла, в котором, кроме них, ничего нет.
pub fn read_list(text: &str) -> Result<Vec<Knob>, ListError> {
    let fields: KnobListFields = toml::from_str(text)
        .map_err(|error| ListError::Whole(Problem::Syntax(error.to_string())))?;
    read(text, KnobRules::default(), fields.knobs)
}

pub fn id_of(name: &str) -> Result<Id, Problem> {
    Id::new(name).ok_or_else(|| Problem::BadId(name.to_owned()))
}

/// Название или пояснение: непустое, в одну строку и не длиннее отведённого места.
pub fn check_text(text: &str, most: usize) -> Result<(), Problem> {
    if text.trim().is_empty() {
        return Err(Problem::Empty);
    }
    if text.chars().count() > most {
        return Err(Problem::TooLong { most });
    }
    if text.chars().any(char::is_control) {
        return Err(Problem::ControlCharacter);
    }
    Ok(())
}

/// Номер строки, в которой стоит байт `offset`.
pub fn line_of(text: &str, offset: usize) -> usize {
    let before = text.as_bytes().get(..offset).unwrap_or(text.as_bytes());
    1 + before.iter().filter(|byte| **byte == b'\n').count()
}
