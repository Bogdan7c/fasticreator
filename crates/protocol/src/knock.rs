//! Как подключение доказывает, чьё оно. Это слова канала: до ядра они не доходят, прав в них нет.
use crate::ConnectorId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Первое сообщение подключения, у которого нет другого доказательства. За ним сразу идёт [`Greeting`](crate::Greeting):
/// ответа на стук не бывает, отвечают на приветствие.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Knock {
    pub connector: ConnectorId,
    pub secret: Secret,
}

/// Секрет коннектора. Его создаёт редактор и показывает один раз.
///
/// Печать для отладки его не раскрывает, поэтому сообщение вместе с ним можно записывать куда угодно.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(extend("minLength" = SHORTEST, "maxLength" = LONGEST, "writeOnly" = true))]
pub struct Secret(String);

/// Короче — уже не секрет, длиннее — не бывает. Не настройки: секрет придумывает редактор, а не человек.
const SHORTEST: usize = 32;
const LONGEST: usize = 256;

/// Это не секрет редактора. Что прислали, ошибка не повторяет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadSecret;

impl fmt::Display for BadSecret {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "expected {SHORTEST} to {LONGEST} visible ASCII characters"
        )
    }
}

impl std::error::Error for BadSecret {}

impl Secret {
    pub fn new(text: impl Into<String>) -> Result<Self, BadSecret> {
        let text = text.into();
        let fits = (SHORTEST..=LONGEST).contains(&text.len());
        let is_plain = text.bytes().all(|byte| byte.is_ascii_graphic());
        (fits && is_plain).then_some(Self(text)).ok_or(BadSecret)
    }

    /// Сам текст. Зовут там, где его сверяют или отдают владельцу, и больше нигде.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Secret {
    type Error = BadSecret;

    fn try_from(text: String) -> Result<Self, BadSecret> {
        Self::new(text)
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> Self {
        secret.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Secret(hidden)")
    }
}
