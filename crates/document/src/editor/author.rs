//! Чья правка: клиент документа и операция, которой он её назвал.
use std::{fmt, sync::Arc};

/// Клиент, который правит документ: окно, сценарий, служба. Числа раздаёт тот, кто клиентов подключает.
///
/// От автора зависит, что отменит Undo, складываются ли буквы в одну запись и чья правка для него чужая.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Author(u64);

impl Author {
    /// Окно человека. Пока других клиентов нет, все правки его.
    pub const OWNER: Self = Self(0);

    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    pub const fn number(self) -> u64 {
        self.0
    }
}

/// Имя операции, данное клиентом: по нему он узнаёт свою правку в записях и в истории.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Operation(Arc<str>);

impl Operation {
    pub fn new(name: &str) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Operation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// Подпись под правкой.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub author: Author,
    /// `None` — операцию не назвали: так у окна.
    pub operation: Option<Operation>,
    /// Как клиент назвал запись истории.
    pub label: Option<Arc<str>>,
}

impl Signature {
    pub const OWNER: Self = Self::of(Author::OWNER);

    /// Подпись без имени операции.
    pub const fn of(author: Author) -> Self {
        Self {
            author,
            operation: None,
            label: None,
        }
    }

    pub const fn named(author: Author, operation: Operation) -> Self {
        Self {
            author,
            operation: Some(operation),
            label: None,
        }
    }

    /// Та же подпись, и записи истории дано имя.
    #[must_use]
    pub fn labelled(self, label: &str) -> Self {
        Self {
            label: Some(label.into()),
            ..self
        }
    }
}
