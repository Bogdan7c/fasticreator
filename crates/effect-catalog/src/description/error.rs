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
    pub(super) fn new(place: Place, problem: impl Into<Problem>) -> Self {
        let problem = problem.into();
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

/// Что не так. Всё, что касается самих ручек, проверяет их крейт.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    #[error(transparent)]
    Knob(#[from] property::description::Problem),
    #[error("format_version {found} is not supported, this version reads {FORMAT_VERSION}")]
    OtherFormat { found: u32 },
    #[error("an effect that draws needs at least one `[[pass]]`")]
    NoPasses,
    #[error("there is no shader file `{0}` next to effect.toml")]
    NoShader(String),
    #[error("there is no picture `{name}`: use {known} or the id of a pass above")]
    PictureNotAbove { name: String, known: &'static str },
    #[error("there is no `[[memory]]` called `{0}`")]
    UnknownMemory(String),
    #[error("the memory `{0}` keeps no previous copy: add `turns = true` to it")]
    DoesNotTurn(String),
    #[error("the knob `{0}` sets up the whole calculation: add `animate = \"never\"` to it")]
    KnobMoves(String),
    #[error("`[[memory]]` and `[[step]]` go together: one is useless without the other")]
    HalfMachine,
    #[error("a transition cannot have memory: it has no past")]
    MemoryOnCut,
    #[error("a `quads` pass needs an `id`: the passes below take its picture by name")]
    NamelessQuads,
    #[error("`{0}` cannot be a field of a WGSL structure: use `_` instead of `-`")]
    BadField(String),
    #[error("there is no knob `{0}`")]
    UnknownKnob(String),
}

/// Поле заполнено не тем: `expected` говорит, чего оно ждёт.
pub(super) fn expected(field: &'static str, expected: &'static str) -> Problem {
    property::description::expected(field, expected).into()
}
