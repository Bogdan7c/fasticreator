//! Номера. У каждого вида свой тип: ревизию не передать вместо номера работы.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! numbers {
    ($($(#[$note:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$note])*
        #[derive(
            Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl fmt::Display for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(out)
            }
        }
    )+};
}

numbers! {
    /// Подтверждённая версия одного варианта. Растёт только от правки: ни навигация, ни проба её не меняют.
    Revision,
    VariantId,
    /// Номер подключения. Его выдаёт ядро: имя из сообщения клиента личностью не считается.
    ClientId,
    JobId,
    ResourceId,
    GestureId,
    /// Место события в общем потоке ядра. Номер один на всех, поэтому клиент видит и пропуски. Дырка без [`Gap`]
    /// значит одно из двух: событие было не для него или было мимолётным и устарело раньше, чем он его прочёл.
    /// Сколько выброшено мимолётных, говорит [`Told`]. Важное и последнее состояние показа или работы без
    /// [`Gap`] не пропадают.
    ///
    /// [`Gap`]: crate::Gap
    /// [`Told`]: crate::Told
    EventNumber,
    /// Вопрос владельцу.
    QuestionId,
    /// Номер вопроса внутри одного подключения: по нему клиент узнаёт ответ.
    RequestId,
}

/// Строка неподходящей длины или с управляющими знаками.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutOfRange;

impl fmt::Display for OutOfRange {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "expected 1 to {LONGEST} printable characters")
    }
}

impl std::error::Error for OutOfRange {}

/// Предел защищает память ядра: номера операций оно хранит. Настройкой он не бывает.
const LONGEST: usize = 128;

macro_rules! words {
    ($($(#[$note:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$note])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(try_from = "String", into = "String")]
        #[schemars(extend("minLength" = 1, "maxLength" = 128))]
        pub struct $name(String);

        impl $name {
            pub fn new(text: impl Into<String>) -> Result<Self, OutOfRange> {
                let text = text.into();
                let fits = (1..=LONGEST).contains(&text.chars().count());
                (fits && !text.chars().any(char::is_control)).then_some(Self(text)).ok_or(OutOfRange)
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = OutOfRange;

            fn try_from(text: String) -> Result<Self, OutOfRange> {
                Self::new(text)
            }
        }

        impl From<$name> for String {
            fn from(name: $name) -> Self {
                name.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(out)
            }
        }
    )+};
}

words! {
    /// Один запуск ядра. Номера клиентов, событий и работ действуют только внутри него.
    SessionId,
    /// Личность проекта. У независимой копии файла она своя.
    ProjectId,
    /// Ключ повтора. Его придумывает клиент: тот же ключ с тем же содержимым второй раз ничего не меняет.
    OperationId,
    /// Как клиент просит себя называть. Прав имя не даёт.
    ClientName,
    /// Подключение, которое владелец завёл в настройках: ему выдают права.
    ConnectorId,
    /// Вид графики.
    LookId,
    /// Формат кадра.
    FormatId,
}

/// Вид объекта документа.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ObjectKind {
    Project,
    Media,
    Track,
    Clip,
    Transition,
    Marker,
    Effect,
    Mask,
    Compound,
    Table,
    /// Предмет, найденный слежением.
    TrackedObject,
    LinkGroup,
}

/// Объект документа. Номер не достаётся другому ни после отмены, ни после открытия файла.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct ObjectId {
    pub kind: ObjectKind,
    pub id: u64,
}

/// В каком монтаже действует правка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sequence {
    /// Главный монтаж проекта.
    #[default]
    Root,
    /// Внутренность составного клипа или графики.
    Compound(u64),
}

/// Адрес правки или чтения. Открытое в чьём-то окне сюда не подставляется: адрес всегда явный.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub variant: VariantId,
    #[serde(default)]
    pub sequence: Sequence,
    /// `None` — основной вид.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<LookId>,
    /// `None` — основной формат кадра.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatId>,
}

impl Place {
    /// Главный монтаж варианта в основном виде и формате.
    pub fn root(variant: VariantId) -> Self {
        Self {
            variant,
            sequence: Sequence::Root,
            look: None,
            format: None,
        }
    }
}
