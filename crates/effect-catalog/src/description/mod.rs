//! Чтение `effect.toml`.
//!
//! Описание пишет кто угодно, в том числе агент, поэтому всё непонятное — отказ с местом и
//! причиной, а не догадка: опечатка в имени поля иначе тихо превратилась бы в заводское значение.
mod error;
mod fields;
mod machine;
mod naming;
mod passes;
mod tile;

#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod tests;

use crate::{
    Effect, EffectFiles, EffectTarget, Role,
    built_in::common_knob,
    effect::{MIX, PACE},
};
use error::Place;
pub use error::{DescriptionError, Problem};
use fields::{EffectFields, TargetField};
pub use machine::MOST_STEPS;
use property::description::{
    KnobRules, ListError, MAX_ABOUT, MAX_NAME, Problem as KnobProblem, check_text, id_of, line_of,
};

/// Версия формата описания, которую понимает эта программа.
pub const FORMAT_VERSION: u32 = 1;

/// Описание — страница текста. Предел нужен чужим файлам: разбирать мегабайты незачем.
const MAX_BYTES: usize = 256 * 1024;
const MAX_TAGS: usize = 16;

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
        let whole = |problem: Problem| DescriptionError::new(Place::File, problem);
        if text.len() > MAX_BYTES {
            return Err(whole(KnobProblem::TooLong { most: MAX_BYTES }.into()));
        }
        let mut fields: EffectFields = toml::from_str(text).map_err(|error| {
            let line = error.span().map(|span| line_of(text, span.start));
            let place = line.map_or(Place::File, Place::Line);
            DescriptionError::new(place, KnobProblem::Syntax(error.message().to_owned()))
        })?;
        if fields.format_version != FORMAT_VERSION {
            return Err(whole(Problem::OtherFormat {
                found: fields.format_version,
            }));
        }
        let field = |name| move |problem| DescriptionError::new(Place::Field(name), problem);
        if fields.tags.len() > MAX_TAGS {
            return Err(field("tags")(KnobProblem::TooMany { most: MAX_TAGS }));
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
        let rules = KnobRules {
            reserved: &[MIX, PACE],
            may_follow_cut: role == Role::Cut,
            is_for_shader: true,
        };
        let mut knobs = property::description::read(text, rules, std::mem::take(&mut fields.knobs))
            .map_err(misplaced)?;
        let has_passes = !fields.passes.is_empty();
        let shaders = passes::Shaders::new(&files, id, &knobs, fields.shared.take());
        let machine = machine::read(text, &mut fields, role, &knobs, &shaders)?;
        let tile = tile::read(fields.tile, role, &knobs)?;
        let passes = passes::read(&shaders, fields.passes, role, &knobs, machine.as_ref())?;
        match (target, drawing) {
            (EffectTarget::Picture, Drawing::ByPasses) if !has_passes => {
                return Err(whole(Problem::NoPasses));
            }
            (EffectTarget::Picture, Drawing::ByPasses) => {
                knobs.push(common_knob(role).clone());
            }
            (EffectTarget::Sound, _) | (_, Drawing::ByRenderer) if has_passes => {
                return Err(field("pass")(KnobProblem::Excess { field: "pass" }));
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
            machine,
            tile,
            fingerprint: files.fingerprint(),
            files,
        })
    }
}

/// Место ошибки в `effect.toml`.
fn misplaced(error: ListError) -> DescriptionError {
    match error {
        ListError::Knob(wrong) => {
            let place = Place::Knob {
                id: wrong.id,
                line: wrong.line,
            };
            DescriptionError::new(place, wrong.problem)
        }
        ListError::Whole(problem) => DescriptionError::new(Place::Field("knob"), problem),
    }
}
