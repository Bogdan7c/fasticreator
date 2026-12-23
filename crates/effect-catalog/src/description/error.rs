//! Что не так в описании эффекта и где именно.
//!
//! Тексты английские, как весь интерфейс: их видит автор эффекта в редакторе, а позже и агент,
//! который этот эффект исправляет.
use super::FORMAT_VERSION;
use std::fmt;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{place}: {problem}")]
pub struct DescriptionError {
    place: Place,
    problem: Problem,
}

impl DescriptionError {
    pub(super) const fn new(place: Place, problem: Problem) -> Self {
        Self { place, problem }
    }

    pub const fn problem(&self) -> &Problem {
        &self.problem
    }

    /// Строка файла, если она известна: на неё можно поставить курсор.
    pub const fn line(&self) -> Option<usize> {
        match self.place {
            Place::Line(line) | Place::Knob { line, .. } | Place::Pass { line, .. } => Some(line),
            Place::File | Place::Field(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    File,
    Field(&'static str),
    Line(usize),
    Knob { id: String, line: usize },
    Pass { number: usize, line: usize },
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File => write!(formatter, "effect.toml"),
            Self::Field(name) => write!(formatter, "effect.toml, `{name}`"),
            Self::Line(line) => write!(formatter, "effect.toml, line {line}"),
            Self::Knob { id, line } => {
                write!(formatter, "effect.toml, line {line}, knob `{id}`")
            }
            Self::Pass { number, line } => {
                write!(formatter, "effect.toml, line {line}, pass {number}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    #[error("{0}")]
    Syntax(String),
    #[error("format_version {found} is not supported, this version reads {FORMAT_VERSION}")]
    OtherFormat { found: u32 },
    #[error("too long, the limit is {most}")]
    TooLong { most: usize },
    #[error("too many entries, the limit is {most}")]
    TooMany { most: usize },
    #[error("must not be empty")]
    Empty,
    #[error("line breaks and control characters are not allowed")]
    ControlCharacter,
    #[error(
        "`{0}` is not a valid id: start with a lowercase latin letter, \
         then use lowercase letters, digits, `-` and `_`"
    )]
    BadId(String),
    #[error("id `{0}` is already taken")]
    RepeatedId(String),
    #[error("id `{0}` is reserved for a knob the program adds itself")]
    ReservedId(String),
    #[error("an effect that draws needs at least one `[[pass]]`")]
    NoPasses,
    #[error("there is no shader file `{0}` next to effect.toml")]
    NoShader(String),
    #[error("there is no picture `{name}`: use {known} or the id of a pass above")]
    PictureNotAbove { name: String, known: &'static str },
    #[error("stage `{0}` is planned but not supported yet")]
    PlannedStage(String),
    #[error("`{0}` cannot be a field of a WGSL structure: use `_` instead of `-`")]
    BadField(String),
    #[error("`course` is only for effects with `applies_to = \"cut\"`")]
    CourseWithoutCut,
    #[error("unknown type `{0}`")]
    UnknownType(String),
    #[error("type `{0}` is planned but not supported yet")]
    PlannedType(String),
    #[error("`{field}` is required for this type")]
    Missing { field: &'static str },
    #[error("`{field}` does not apply to this type")]
    Excess { field: &'static str },
    #[error("`{field}` must be {expected}")]
    Expected {
        field: &'static str,
        expected: &'static str,
    },
    #[error("`slider` must lie inside `limits`")]
    SliderOutsideLimits,
    #[error("`default` must lie inside `slider`")]
    DefaultOutsideSlider,
    #[error("`default` must lie inside `limits`")]
    DefaultOutsideLimits,
    #[error("`default` must be one of the options")]
    DefaultNotAnOption,
    #[error("this type cannot change smoothly, use \"step\" or \"never\"")]
    CannotBeSmooth,
    #[error("there is no knob `{0}`")]
    UnknownKnob(String),
    #[error("the condition refers to `{0}`, which must be a knob declared above")]
    ConditionNotAbove(String),
    #[error("a condition can only test a boolean or an enum, `{0}` is neither")]
    ConditionNotDiscrete(String),
    #[error("the condition tests `{knob}` for a value it never has")]
    ConditionNeverHolds { knob: String },
}
