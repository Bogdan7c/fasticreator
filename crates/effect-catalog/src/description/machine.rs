//! Память и шаги инструмента из описания: сходятся ли имена и не просят ли слишком много.
use super::{
    error::{DescriptionError, Place, Problem, expected},
    fields::{CountField, EffectFields, MemoryFields, StepFields},
    passes::{Shaders, fixed_values},
};
use crate::{Count, Machine, MachineStep, Memory, MemoryShape, Role};
use property::{
    Id, Interpolation, Knob, KnobKind,
    description::{Problem as KnobProblem, conditions, id_of, line_of},
};
use std::ops::RangeInclusive;

/// Пределы бережют видеокарту и видеопамять того, кто возьмёт чужой инструмент. Это не настройки вкуса: внутри них автор
/// решает сам.
const MOST_MEMORIES: usize = 8;
pub const MOST_STEPS: usize = 16;
const LIST: RangeInclusive<u32> = 1..=1_000_000;
const ROWS: RangeInclusive<u32> = 8..=1024;
const REPEATS: RangeInclusive<u32> = 1..=64;
const PACE: RangeInclusive<u32> = 1..=240;
/// Столько шагов в секунду, если автор не сказал другого: как у всей остальной физики.
const USUAL_PACE: u32 = 60;

/// `None` — эффект памяти не просит.
pub(super) fn read(
    text: &str,
    fields: &mut EffectFields,
    role: Role,
    knobs: &[Knob],
    shaders: &Shaders<'_>,
) -> Result<Option<Machine>, DescriptionError> {
    let field = |name| move |problem: Problem| DescriptionError::new(Place::Field(name), problem);
    let memories = std::mem::take(&mut fields.memories);
    let steps = std::mem::take(&mut fields.steps);
    if memories.is_empty() && steps.is_empty() {
        let stray = [
            ("steps_per_second", fields.steps_per_second.is_some()),
            ("warm_up", fields.warm_up.is_some()),
        ];
        return match stray.into_iter().find(|(_, is_set)| *is_set) {
            Some((name, _)) => Err(field(name)(KnobProblem::Excess { field: name }.into())),
            None => Ok(None),
        };
    }
    if role == Role::Cut {
        return Err(field("memory")(Problem::MemoryOnCut));
    }
    for (name, found, most) in [
        ("memory", memories.len(), MOST_MEMORIES),
        ("step", steps.len(), MOST_STEPS),
    ] {
        if found == 0 {
            return Err(field(name)(Problem::HalfMachine));
        }
        if found > most {
            return Err(field(name)(KnobProblem::TooMany { most }.into()));
        }
    }
    let pace = fields.steps_per_second.unwrap_or(USUAL_PACE);
    if !PACE.contains(&pace) {
        return Err(field("steps_per_second")(expected(
            "steps_per_second",
            "a number from 1 to 240",
        )));
    }
    let warm_up = fields.warm_up.take().map(|name| still_knob(name, knobs));
    let warm_up = warm_up.transpose().map_err(field("warm_up"))?;
    let mut known: Vec<Memory> = Vec::new();
    for spanned in memories {
        let line = line_of(text, spanned.span().start);
        let own = memory(spanned.into_inner(), &known, knobs)
            .map_err(|problem| DescriptionError::new(Place::Line(line), problem))?;
        known.push(own);
    }
    let steps = steps.into_iter().map(|spanned| {
        let line = line_of(text, spanned.span().start);
        step(spanned.into_inner(), &known, knobs, shaders)
            .map_err(|problem| DescriptionError::new(Place::Line(line), problem))
    });
    Ok(Some(Machine {
        steps_per_second: pace,
        warm_up,
        steps: steps.collect::<Result<_, _>>()?,
        memories: known,
    }))
}

fn number_knob<'a>(name: &str, knobs: &'a [Knob]) -> Option<&'a Knob> {
    let mut knobs = knobs.iter();
    knobs.find(|knob| knob.id().as_str() == name && matches!(knob.kind(), KnobKind::Number(_)))
}

/// Ручка, от которой зависит весь расчёт целиком: меняться посреди клипа ей нельзя.
fn still_knob(name: String, knobs: &[Knob]) -> Result<Id, Problem> {
    let Some(knob) = number_knob(&name, knobs) else {
        return Err(Problem::UnknownKnob(name));
    };
    if knob.interpolation() != Interpolation::Never {
        return Err(Problem::KnobMoves(name));
    }
    Ok(knob.id())
}

fn memory(fields: MemoryFields, known: &[Memory], knobs: &[Knob]) -> Result<Memory, Problem> {
    let id = id_of(&fields.id)?;
    if known.iter().any(|other| other.id == id) {
        return Err(KnobProblem::RepeatedId(fields.id).into());
    }
    let is_type =
        |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '<' | '>');
    if fields.of.is_empty() || !fields.of.chars().all(is_type) {
        return Err(expected(
            "of",
            "a WGSL type: `f32`, `vec4f`, `atomic<u32>` or your own struct",
        ));
    }
    let shape = match (fields.count, fields.rows) {
        (Some(count), None) => {
            const HINT: &str = "from 1 to 1000000, or `{ knob = \"a number knob\", most = … }`";
            MemoryShape::List(steady(
                count_of(count, ("count", HINT, LIST), knobs)?,
                knobs,
            )?)
        }
        (None, Some(rows)) => {
            const HINT: &str = "from 8 to 1024, or `{ knob = \"a number knob\", most = … }`";
            MemoryShape::Grid(steady(count_of(rows, ("rows", HINT, ROWS), knobs)?, knobs)?)
        }
        _ => {
            return Err(expected(
                "count",
                "either `count` for a list or `rows` for a grid",
            ));
        }
    };
    Ok(Memory {
        id,
        item: fields.of,
        shape,
        turns: fields.turns,
    })
}

/// Памяти посреди клипа больше не станет.
fn steady(count: Count, knobs: &[Knob]) -> Result<Count, Problem> {
    if let Count::Knob { knob, .. } = count {
        still_knob(knob.as_str().to_owned(), knobs)?;
    }
    Ok(count)
}

fn count_of(
    field: CountField,
    (name, hint, limits): (&'static str, &'static str, RangeInclusive<u32>),
    knobs: &[Knob],
) -> Result<Count, Problem> {
    let wrong = || expected(name, hint);
    match field {
        CountField::Fixed(count) if limits.contains(&count) => Ok(Count::Fixed(count)),
        CountField::Fixed(_) => Err(wrong()),
        CountField::Knob { knob, most } => {
            let own = number_knob(&knob, knobs).ok_or(Problem::UnknownKnob(knob))?;
            if !limits.contains(&most) {
                return Err(wrong());
            }
            Ok(Count::Knob {
                knob: own.id(),
                most,
            })
        }
    }
}

fn step(
    fields: StepFields,
    memories: &[Memory],
    knobs: &[Knob],
    shaders: &Shaders<'_>,
) -> Result<MachineStep, Problem> {
    let named = |name: String| {
        let id = Id::new(&name);
        let own = memories.iter().find(|memory| Some(memory.id) == id);
        own.ok_or(Problem::UnknownMemory(name))
    };
    let mut turns = Vec::new();
    for name in fields.turn {
        let own = named(name)?;
        if !own.turns {
            return Err(Problem::DoesNotTurn(own.id.as_str().to_owned()));
        }
        turns.push(own.id);
    }
    let repeat = fields.repeat.unwrap_or(CountField::Fixed(1));
    const HINT: &str = "from 1 to 64, or `{ knob = \"a number knob\", most = … }`";
    Ok(MachineStep {
        shader: shaders.named(&fields.shader)?,
        over: named(fields.over)?.id,
        repeat: count_of(repeat, ("repeat", HINT, REPEATS), knobs)?,
        turns,
        values: fixed_values(fields.values, knobs)?,
        runs_when: conditions(fields.when, knobs)?,
    })
}
