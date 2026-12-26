//! Проходы из описания: на месте ли шейдеры и на то ли они ссылаются.
use super::{
    error::{DescriptionError, Place, Problem, expected},
    fields::{CanvasField, PassFields},
};
use crate::{Canvas, EffectFiles, Machine, Pass, PassPicture, Role, Shader, Stage};
use property::{
    Id, Knob, KnobKind, KnobValue, Unit,
    description::{Problem as KnobProblem, conditions, id_of, line_of, single},
};
use std::{collections::BTreeMap, fmt::Write as _};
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
/// Проход, который рисует картинку целиком, и проход, который ставит прямоугольники по местам памяти.
const DRAWS: &str = "draw";
const QUADS: &str = "quads";

/// Шейдеры рядом с описанием.
pub(super) struct Shaders<'a> {
    pub(super) files: &'a EffectFiles,
    pub(super) effect: Id,
    /// Постоянные с номерами вариантов списков.
    pub(super) names: String,
    /// Имя файла, который дописывают к каждому шейдеру.
    pub(super) shared: Option<String>,
}

impl<'a> Shaders<'a> {
    pub(super) fn new(
        files: &'a EffectFiles,
        effect: Id,
        knobs: &[Knob],
        shared: Option<String>,
    ) -> Self {
        Self {
            files,
            effect,
            names: option_names(knobs),
            shared,
        }
    }

    pub(super) fn named(&self, file: &str) -> Result<Shader, Problem> {
        let text = |file: &str| {
            let text = self.files.shaders.get(file);
            let text = text.ok_or_else(|| Problem::NoShader(file.to_owned()))?;
            if text.len() > MAX_SHADER_BYTES {
                let most = MAX_SHADER_BYTES;
                return Err(Problem::from(KnobProblem::TooLong { most }));
            }
            Ok(text)
        };
        let own = text(file)?;
        // Имена стоят в первой строке автора, а общий файл — после его текста: номера строк в ошибках остаются верными.
        let mut whole = format!("{}{own}", self.names);
        if let Some(shared) = &self.shared {
            whole.push('\n');
            whole += text(shared)?;
        }
        Ok(Shader::new(&format!("{}/{file}", self.effect), whole))
    }
}

pub(super) fn read(
    shaders: &Shaders<'_>,
    fields: Vec<Spanned<PassFields>>,
    role: Role,
    knobs: &[Knob],
    machine: Option<&Machine>,
) -> Result<Vec<Pass>, DescriptionError> {
    if fields.len() > MAX_PASSES {
        let problem = KnobProblem::TooMany { most: MAX_PASSES };
        return Err(DescriptionError::new(Place::Field("pass"), problem));
    }
    let mut passes: Vec<Pass> = Vec::with_capacity(fields.len());
    for spanned in fields {
        let line = line_of(&shaders.files.description, spanned.span().start);
        let place = Place::Pass {
            number: passes.len() + 1,
            line,
        };
        let pass = pass(
            spanned.into_inner(),
            role,
            &passes,
            knobs,
            (shaders, machine),
        )
        .map_err(|problem| DescriptionError::new(place, problem))?;
        passes.push(pass);
    }
    Ok(passes)
}

fn pass(
    mut fields: PassFields,
    role: Role,
    above: &[Pass],
    knobs: &[Knob],
    (shaders, machine): (&Shaders<'_>, Option<&Machine>),
) -> Result<Pass, Problem> {
    let stage = match fields.stage.as_deref() {
        None | Some(DRAWS) => Stage::Picture,
        Some(QUADS) => {
            let name = fields.over.take().unwrap_or_default();
            let id =
                Id::new(&name).filter(|id| machine.is_some_and(|own| own.place_of(*id).is_some()));
            if fields.id.is_none() {
                return Err(Problem::NamelessQuads);
            }
            Stage::Quads {
                over: id.ok_or(Problem::UnknownMemory(name))?,
            }
        }
        Some(_) => return Err(expected("stage", "\"draw\" or \"quads\"")),
    };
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
    Ok(Pass {
        id,
        stage,
        shader: shaders.named(&fields.shader)?,
        canvas: canvas(fields.canvas, knobs)?,
        over: fields.over.map(picture).transpose()?,
        pictures: fields
            .with
            .into_iter()
            .map(picture)
            .collect::<Result<_, _>>()?,
        values: fixed_values(fields.values, knobs)?,
        runs_when: conditions(fields.when, knobs)?,
    })
}

/// Постоянные поля `Params`.
pub(super) fn fixed_values(
    fields: BTreeMap<String, Value>,
    knobs: &[Knob],
) -> Result<Vec<(&'static str, KnobValue)>, Problem> {
    let mut values = Vec::with_capacity(fields.len());
    for (name, value) in fields {
        let field = id_of(&name)?;
        if name.contains('-') {
            return Err(Problem::BadField(name));
        }
        if knobs.iter().any(|knob| knob.field() == name) {
            return Err(KnobProblem::RepeatedId(name).into());
        }
        values.push((field.as_str(), fixed_value(&value)?));
    }
    Ok(values)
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
