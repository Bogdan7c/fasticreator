//! Чтение `effect.toml`.
//!
//! Описание пишет кто угодно, в том числе агент, поэтому всё непонятное — отказ с местом и
//! причиной, а не догадка: опечатка в имени поля иначе тихо превратилась бы в заводское значение.
mod error;
mod fields;
mod knobs;
mod naming;
mod passes;
mod shapes;
mod tile;
mod toning;

#[cfg(test)]
mod tests;

use crate::{
    Effect, EffectFiles, EffectTarget, Id, Role,
    knob::{MIX, PACE},
};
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

/// Кто рисует эффект.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drawing {
    /// Шейдеры, которые лежат рядом с описанием.
    ByPasses,
    /// Сам рендер: таблице цвета нужны числа из её файла.
    ByRenderer,
}

impl Effect {
    /// Читает и проверяет эффект целиком. Сами шейдеры проверяет рендер: у него их договор.
    pub fn from_files(files: EffectFiles) -> Result<Self, DescriptionError> {
        Self::read(files, Drawing::ByPasses)
    }

    pub(crate) fn read(files: EffectFiles, drawing: Drawing) -> Result<Self, DescriptionError> {
        let text = files.description.as_str();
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
        let id = id_of(&fields.id).map_err(field("id"))?;
        let (role, target) = match fields.applies_to {
            TargetField::Picture => (Role::Clip, EffectTarget::Picture),
            TargetField::Sound => (Role::Clip, EffectTarget::Sound),
            TargetField::Cut => (Role::Cut, EffectTarget::Picture),
        };
        let mut knobs = knobs::read(text, role, fields.knobs)?;
        let tile = tile::read(fields.tile, role, &knobs)?;
        let has_passes = !fields.passes.is_empty();
        let passes = passes::read(&files, id, fields.passes, role, &knobs)?;
        match (target, drawing) {
            (EffectTarget::Picture, Drawing::ByPasses) if !has_passes => {
                return Err(whole(Problem::NoPasses));
            }
            (EffectTarget::Picture, Drawing::ByPasses) => {
                knobs.push(match role {
                    Role::Clip => knobs::mix(id_of(MIX).map_err(whole)?),
                    Role::Cut => knobs::pace(id_of(PACE).map_err(whole)?),
                });
            }
            (EffectTarget::Sound, _) | (_, Drawing::ByRenderer) if has_passes => {
                return Err(field("pass")(Problem::Excess { field: "pass" }));
            }
            _ => {}
        }
        Ok(Self {
            id,
            name: fields.name,
            about: fields.about,
            category: fields.category,
            role,
            target,
            tags: fields.tags,
            version: fields.version,
            author: fields.author,
            license: fields.license,
            knobs,
            passes,
            tile,
            fingerprint: files.fingerprint(),
            files,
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
