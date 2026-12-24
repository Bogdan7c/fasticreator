//! Что не так в описании ручки.
//!
//! Тексты английские, как весь интерфейс: их видит автор описания, а позже и агент.
use thiserror::Error;

/// Ручка, в которой нашлась ошибка.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("line {line}, knob `{id}`: {problem}")]
pub struct KnobError {
    pub id: String,
    pub line: usize,
    pub problem: Problem,
}

/// Почему список ручек не прочитан.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ListError {
    #[error(transparent)]
    Knob(#[from] KnobError),
    /// Ошибка не в одной ручке: их слишком много или файл не читается.
    #[error("{0}")]
    Whole(Problem),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    #[error("{0}")]
    Syntax(String),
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
    #[error("the condition refers to `{0}`, which must be a knob declared above")]
    ConditionNotAbove(String),
    #[error("a condition can only test a boolean or an enum, `{0}` is neither")]
    ConditionNotDiscrete(String),
    #[error("the condition tests `{knob}` for a value it never has")]
    ConditionNeverHolds { knob: String },
}
