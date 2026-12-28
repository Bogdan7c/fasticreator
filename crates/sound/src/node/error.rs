//! Что не так в описании узла. Тексты английские, как весь интерфейс: их видит автор узла, а позже и агент.
use property::description::Problem as KnobProblem;
use std::fmt;
use thiserror::Error;

/// Где в `node.toml` нашлась ошибка.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    File,
    Line(usize),
    Field(&'static str),
    Knob { id: String, line: usize },
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File => write!(formatter, "node.toml"),
            Self::Line(line) => write!(formatter, "node.toml, line {line}"),
            Self::Field(name) => write!(formatter, "node.toml, `{name}`"),
            Self::Knob { id, line } => write!(formatter, "node.toml, line {line}, knob `{id}`"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{place}: {problem}")]
pub struct NodeError {
    pub place: Place,
    pub problem: Problem,
}

impl NodeError {
    pub(super) fn new(place: Place, problem: impl Into<Problem>) -> Self {
        Self {
            place,
            problem: problem.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Problem {
    #[error(transparent)]
    Knob(#[from] KnobProblem),
    #[error("format {found} is not supported, this program reads format {known}")]
    OtherFormat { found: u32, known: u32 },
    #[error("`{0}` is not a number knob of this node")]
    UnknownKnob(String),
    #[error("a voice cannot keep `{0}`: the node has no such knob")]
    UnknownKept(String),
    #[error(
        "a knob of this type cannot drive a sound node: use float, integer, seed, boolean or enum"
    )]
    KnobWithoutNumber,
    #[error("only a knob in hertz can be accumulated into a phase")]
    NotAFrequency,
    #[error("the shader would see two things called `{0}`")]
    NameTaken(String),
    #[error("a node that remembers the past must run `over = \"channels\"`")]
    MemoryOverFrames,
    #[error("a generator has no audio inputs, an effect has one or more, a mixer has two or more")]
    InputsDoNotFitKind,
}
