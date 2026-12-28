//! Что не так с присланным значением: постоянное имя причины, поле и числа к нему.
use crate::reasons;
use protocol::{ObjectId, Refusal, RefusalCode};
use serde::de::{self, Expected, Unexpected};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

/// Шаг к полю внутри входа команды.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Step {
    Field(String),
    Item(usize),
}

/// Отказ разбора. Путь к полю собирается изнутри наружу: каждый, кто разбирал вложенное, добавляет своё имя.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    code: RefusalCode,
    reason: &'static str,
    /// От внутреннего к наружному.
    path: Vec<Step>,
    object: Option<Box<ObjectId>>,
    details: BTreeMap<&'static str, Value>,
}

impl Fault {
    pub(crate) const fn new(reason: &'static str) -> Self {
        Self::with_code(RefusalCode::Malformed, reason)
    }

    pub(crate) const fn with_code(code: RefusalCode, reason: &'static str) -> Self {
        Self {
            code,
            reason,
            path: Vec::new(),
            object: None,
            details: BTreeMap::new(),
        }
    }

    /// Значение подходящего вида, но не такое, каким его ждут: «время», «цвет», «имя ручки».
    pub(crate) fn unreadable(expected: &'static str) -> Self {
        Self::new(reasons::VALUE_UNREADABLE).with("expected", expected)
    }

    pub(crate) fn wrong_type(expected: &'static str, got: &Value) -> Self {
        Self::new(reasons::VALUE_WRONG_TYPE)
            .with("expected", expected)
            .with("got", type_word(got))
    }

    #[must_use]
    pub(crate) fn with(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        self.details.insert(name, value.into());
        self
    }

    #[must_use]
    pub(crate) fn about(mut self, object: ObjectId) -> Self {
        self.object = Some(Box::new(object));
        self
    }

    /// Беда случилась внутри этого поля.
    #[must_use]
    pub(crate) fn inside(mut self, field: &str) -> Self {
        self.path.push(Step::Field(field.to_owned()));
        self
    }

    /// То же поле у операции зовётся иначе.
    #[must_use]
    pub(crate) fn renamed(mut self, from: &str, to: &str) -> Self {
        for step in &mut self.path {
            if matches!(step, Step::Field(name) if name == from) {
                *step = Step::Field(to.to_owned());
            }
        }
        self
    }

    /// Беда случилась в этом по счёту элементе списка.
    #[must_use]
    pub(crate) fn at_item(mut self, index: usize) -> Self {
        self.path.push(Step::Item(index));
        self
    }

    /// Беда случилась по этому пути, от наружного к внутреннему; номер в списке записан как «[2]».
    #[must_use]
    pub(crate) fn at_path(mut self, path: &[String]) -> Self {
        for step in path.iter().rev() {
            let item = step
                .strip_prefix('[')
                .and_then(|step| step.strip_suffix(']'));
            self = match item.and_then(|index| index.parse().ok()) {
                Some(index) => self.at_item(index),
                None => self.inside(step),
            };
        }
        self
    }

    pub(crate) const fn is_about_something(&self) -> bool {
        self.object.is_some()
    }

    pub(crate) fn is_about(&self, object: &ObjectId) -> bool {
        self.object.as_deref() == Some(object)
    }

    /// Поле одной строкой: «keys[2].at».
    fn field(&self) -> Option<String> {
        let mut text = String::new();
        for step in self.path.iter().rev() {
            match step {
                Step::Field(name) => {
                    if !text.is_empty() {
                        text.push('.');
                    }
                    text.push_str(name);
                }
                Step::Item(index) => text.push_str(&format!("[{index}]")),
            }
        }
        (!text.is_empty()).then_some(text)
    }

    pub const fn reason(&self) -> &'static str {
        self.reason
    }
}

/// Как вид значения называется в отказе.
const fn type_word(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

impl From<Fault> for Refusal {
    fn from(fault: Fault) -> Self {
        let field = fault.field();
        let mut refusal = Self::new(fault.code).because(fault.reason);
        if let Some(object) = fault.object {
            refusal = refusal.about(*object);
        }
        if let Some(field) = field {
            refusal = refusal.in_field(field);
        }
        for (name, value) in fault.details {
            refusal = refusal.with(name, value);
        }
        refusal
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}", self.reason)?;
        match self.field() {
            Some(field) => write!(out, " in {field}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Fault {}

/// Ошибки, которые сообщает сам serde, пока собирает тип из разобранного значения.
impl de::Error for Fault {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self::new(reasons::VALUE_UNREADABLE).with("why", message.to_string())
    }

    fn invalid_type(got: Unexpected<'_>, expected: &dyn Expected) -> Self {
        Self::new(reasons::VALUE_WRONG_TYPE)
            .with("got", got.to_string())
            .with("expected", expected.to_string())
    }

    /// Число не влезает в свой тип или строка не похожа на то, что здесь ждут.
    fn invalid_value(got: Unexpected<'_>, expected: &dyn Expected) -> Self {
        let is_number = matches!(
            got,
            Unexpected::Signed(_) | Unexpected::Unsigned(_) | Unexpected::Float(_)
        );
        let fault = if is_number {
            Self::with_code(RefusalCode::OutOfRange, reasons::VALUE_OUT_OF_RANGE)
        } else {
            Self::new(reasons::VALUE_UNREADABLE)
        };
        fault
            .with("got", got.to_string())
            .with("expected", expected.to_string())
    }

    fn invalid_length(length: usize, expected: &dyn Expected) -> Self {
        Self::new(reasons::VALUE_WRONG_LENGTH)
            .with("got", length)
            .with("expected", expected.to_string())
    }

    fn unknown_variant(got: &str, allowed: &'static [&'static str]) -> Self {
        Self::new(reasons::VALUE_UNKNOWN_NAME)
            .with("got", got)
            .with("allowed", allowed)
    }

    fn unknown_field(got: &str, allowed: &'static [&'static str]) -> Self {
        Self::new(reasons::FIELD_UNKNOWN)
            .with("allowed", allowed)
            .inside(got)
    }

    fn missing_field(field: &'static str) -> Self {
        Self::new(reasons::FIELD_MISSING).inside(field)
    }

    fn duplicate_field(field: &'static str) -> Self {
        Self::new(reasons::VALUE_UNREADABLE).inside(field)
    }
}
