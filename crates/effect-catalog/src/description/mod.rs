//! Чтение `effect.toml`.
//!
//! Описание пишет кто угодно, в том числе агент, поэтому всё непонятное — отказ с местом и
//! причиной, а не догадка: опечатка в имени поля иначе тихо превратилась бы в заводское значение.
mod error;
mod fields;
mod knobs;

#[cfg(test)]
mod tests;

use crate::{Effect, EffectTarget, Id};
use error::Place;
pub use error::{DescriptionError, Problem};
use fields::{EffectFields, TargetField};

/// Версия формата описания, которую понимает эта программа.
pub const FORMAT_VERSION: u32 = 1;

/// Описание — страница текста. Предел нужен чужим файлам: разбирать мегабайты незачем.
const MAX_BYTES: usize = 256 * 1024;
const MAX_KNOBS: usize = 64;
const MAX_TAGS: usize = 16;
/// Предел названия и раздела: длиннее не поместится ни в плитку, ни в строку инспектора.
const MAX_NAME: usize = 48;
/// Предел пояснения: это подсказка, а не статья.
const MAX_ABOUT: usize = 400;

impl Effect {
    /// Читает и проверяет описание целиком.
    pub fn from_toml(text: &str) -> Result<Self, DescriptionError> {
        let whole = |problem| DescriptionError::new(Place::File, problem);
        if text.len() > MAX_BYTES {
            return Err(whole(Problem::TooLong { most: MAX_BYTES }));
        }
        let fields: EffectFields = toml::from_str(text).map_err(|error| {
            let line = error.span().map(|span| line_of(text, span.start));
            let place = line.map_or(Place::File, Place::Line);
            DescriptionError::new(place, Problem::Syntax(error.message().to_owned()))
        })?;
        if fields.format_version != FORMAT_VERSION {
            return Err(whole(Problem::OtherFormat {
                found: fields.format_version,
            }));
        }
        let field = |name| move |problem| DescriptionError::new(Place::Field(name), problem);
        if fields.tags.len() > MAX_TAGS {
            return Err(field("tags")(Problem::TooMany { most: MAX_TAGS }));
        }
        for tag in &fields.tags {
            check_text(tag, MAX_NAME).map_err(field("tags"))?;
        }
        let optional = [
            ("version", &fields.version),
            ("author", &fields.author),
            ("license", &fields.license),
        ];
        for (name, value) in optional {
            if let Some(value) = value {
                check_text(value, MAX_NAME).map_err(field(name))?;
            }
        }
        check_text(&fields.name, MAX_NAME).map_err(field("name"))?;
        check_text(&fields.about, MAX_ABOUT).map_err(field("about"))?;
        check_text(&fields.category, MAX_NAME).map_err(field("category"))?;
        Ok(Self {
            id: id_of(&fields.id).map_err(field("id"))?,
            name: fields.name,
            about: fields.about,
            category: fields.category,
            target: match fields.applies_to {
                TargetField::Picture => EffectTarget::Picture,
                TargetField::Sound => EffectTarget::Sound,
            },
            tags: fields.tags,
            version: fields.version,
            author: fields.author,
            license: fields.license,
            knobs: knobs::read(text, fields.knobs)?,
        })
    }
}

fn id_of(name: &str) -> Result<Id, Problem> {
    Id::new(name).ok_or_else(|| Problem::BadId(name.to_owned()))
}

/// Название или пояснение: непустое, в одну строку и не длиннее отведённого места.
fn check_text(text: &str, most: usize) -> Result<(), Problem> {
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
fn line_of(text: &str, offset: usize) -> usize {
    let before = text.as_bytes().get(..offset).unwrap_or(text.as_bytes());
    1 + before.iter().filter(|byte| **byte == b'\n').count()
}
