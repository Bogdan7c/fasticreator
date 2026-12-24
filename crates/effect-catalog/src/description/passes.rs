//! Проходы из описания: на месте ли шейдеры и на то ли они ссылаются.
use super::{
    error::{DescriptionError, Place, Problem, expected},
    fields::{CanvasField, PassFields},
};
use crate::{Canvas, EffectFiles, Pass, PassPicture, Role, Shader};
use property::{
    Id, Knob, KnobKind, KnobValue, Unit,
    description::{Problem as KnobProblem, conditions, id_of, line_of, single},
};
use std::fmt::Write as _;
use toml::{Spanned, Value};

const MAX_PASSES: usize = 16;
const MAX_PICTURES: usize = 4;
const MAX_SHADER_BYTES: usize = 256 * 1024;
/// Холст меньше этой доли — уже не картинка, а несколько точек.
const SMALLEST_SHARE: f32 = 1.0 / 64.0;
/// Так называется картинка до эффекта, а у перехода — обе его стороны.
const ORIGINAL: &str = "original";
const OUTGOING: &str = "outgoing";
const INCOMING: &str = "incoming";
/// Проход, который рисует. Вычислительные ещё впереди.
const DRAWS: &str = "draw";
const COMPUTES: &str = "compute";

pub(super) fn read(
    files: &EffectFiles,
    effect: Id,
    fields: Vec<Spanned<PassFields>>,
    role: Role,
    knobs: &[Knob],
) -> Result<Vec<Pass>, DescriptionError> {
    if fields.len() > MAX_PASSES {
        let problem = KnobProblem::TooMany { most: MAX_PASSES };
        return Err(DescriptionError::new(Place::Field("pass"), problem));
    }
    let names = option_names(knobs);
    let mut passes: Vec<Pass> = Vec::with_capacity(fields.len());
    for spanned in fields {
        let line = line_of(&files.description, spanned.span().start);
        let place = Place::Pass {
            number: passes.len() + 1,
            line,
        };
        let shader = |file: &str| shader(files, effect, file, &names);
        let pass = pass(spanned.into_inner(), role, &passes, knobs, shader)
            .map_err(|problem| DescriptionError::new(place, problem))?;
        passes.push(pass);
    }
    Ok(passes)
}

fn pass(
    fields: PassFields,
    role: Role,
    above: &[Pass],
    knobs: &[Knob],
    shader: impl Fn(&str) -> Result<Shader, Problem>,
) -> Result<Pass, Problem> {
    match fields.stage.as_deref() {
        None | Some(DRAWS) => {}
        Some(COMPUTES) => return Err(Problem::PlannedStage(COMPUTES.to_owned())),
        Some(_) => return Err(expected("stage", "\"draw\"")),
    }
    let id = fields.id.as_deref().map(id_of).transpose()?;
    if let Some(id) = id {
        let is_taken = above.iter().any(|pass| pass.id == Some(id));
        if is_taken || matches!(id.as_str(), ORIGINAL | OUTGOING | INCOMING) {
            return Err(KnobProblem::RepeatedId(id.as_str().to_owned()).into());
        }
    }
    if fields.with.len() > MAX_PICTURES {
        return Err(KnobProblem::TooMany { most: MAX_PICTURES }.into());
    }
    let picture = |name: String| match (role, name.as_str()) {
        (Role::Clip, ORIGINAL) | (Role::Cut, OUTGOING) => Ok(PassPicture::Original),
        (Role::Cut, INCOMING) => Ok(PassPicture::Incoming),
        _ => {
            let pass = Id::new(&name).filter(|id| above.iter().any(|pass| pass.id == Some(*id)));
            let known = match role {
                Role::Clip => "`original`",
                Role::Cut => "`outgoing`, `incoming`",
            };
            pass.map(PassPicture::Pass)
                .ok_or(Problem::PictureNotAbove { name, known })
        }
    };
    let mut values = Vec::with_capacity(fields.values.len());
    for (name, value) in fields.values {
        let field = id_of(&name)?;
        if name.contains('-') {
            return Err(Problem::BadField(name));
        }
        if knobs.iter().any(|knob| knob.field() == name) {
            return Err(KnobProblem::RepeatedId(name).into());
        }
        values.push((field.as_str(), fixed_value(&value)?));
    }
    Ok(Pass {
        id,
        shader: shader(&fields.shader)?,
        canvas: canvas(fields.canvas, knobs)?,
        over: fields.over.map(picture).transpose()?,
        pictures: fields
            .with
            .into_iter()
            .map(picture)
            .collect::<Result<_, _>>()?,
        values,
        runs_when: conditions(fields.when, knobs)?,
    })
}

fn shader(files: &EffectFiles, effect: Id, file: &str, names: &str) -> Result<Shader, Problem> {
    let text = files.shaders.get(file);
    let text = text.ok_or_else(|| Problem::NoShader(file.to_owned()))?;
    if text.len() > MAX_SHADER_BYTES {
        return Err(KnobProblem::TooLong {
            most: MAX_SHADER_BYTES,
        }
        .into());
    }
    // Имена стоят в первой строке автора: номера строк в ошибках остаются верными.
    Ok(Shader::new(
        &format!("{effect}/{file}"),
        format!("{names}{text}"),
    ))
}

/// Вариант списка приходит в шейдер числом, а сравнивают его с именем: `SHAPE_BLADES`. Новый
/// вариант в середине списка поэтому ничего не ломает.
fn option_names(knobs: &[Knob]) -> String {
    let mut names = String::new();
    for knob in knobs {
        let KnobKind::Choice(choice) = knob.kind() else {
            continue;
        };
        for (number, option) in choice.options().iter().enumerate() {
            let name = format!("{}_{}", knob.field(), option.id.as_str().replace('-', "_"));
            // Запись в строку не бывает неудачной.
            let _ = write!(names, "const {}: f32 = {number}.0; ", name.to_uppercase());
        }
    }
    names
}

fn canvas(field: Option<CanvasField>, knobs: &[Knob]) -> Result<Canvas, Problem> {
    match field {
        None => Ok(Canvas::Share(1.0)),
        Some(CanvasField::Share(share)) => {
            let share = share as f32;
            let is_fitting = (SMALLEST_SHARE..=1.0).contains(&share);
            is_fitting
                .then_some(Canvas::Share(share))
                .ok_or(expected("canvas", "a share from 0.016 to 1"))
        }
        Some(CanvasField::Within { knob, most }) => {
            const HINT: &str = "`{ knob = \"a knob in pixels\", most = 4 or more }`";
            let known = knobs.iter().find(|item| item.id().as_str() == knob);
            let is_length = |item: &&Knob| matches!(item.kind(), KnobKind::Number(number) if number.unit() == Unit::Pixels);
            let knob = known.filter(is_length).ok_or(expected("canvas", HINT))?;
            let most = most as f32;
            if !(most.is_finite() && most >= 4.0) {
                return Err(expected("canvas", HINT));
            }
            Ok(Canvas::Within {
                knob: knob.id(),
                most,
            })
        }
    }
}

fn fixed_value(value: &Value) -> Result<KnobValue, Problem> {
    let numbers = match value {
        Value::Array(parts) => parts.iter().map(single).collect::<Option<Vec<_>>>(),
        _ => single(value).map(|number| vec![number]),
    };
    match numbers.as_deref() {
        Some(&[x]) => Ok(KnobValue::Number(x)),
        Some(&[x, y]) => Ok(KnobValue::Vector2([x, y])),
        Some(&[x, y, z]) => Ok(KnobValue::Vector3([x, y, z])),
        Some(&[x, y, z, w]) => Ok(KnobValue::Vector4([x, y, z, w])),
        _ => Err(expected("values", "numbers or lists of 2 to 4 numbers")),
    }
}
