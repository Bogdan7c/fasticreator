//! Канал между редактором и его помощником: по одной строке JSON на сообщение.
//!
//! Помощников два: один пишет ролик, другой считает кадры впрок. Задания у них свои, а рассказывают о работе
//! они одинаково, поэтому ни один из них не знает о другом ради общего языка.
use crate::engine::refusal::EngineRefusal;
use media_engine::error::EngineError;
use serde::{Deserialize, Serialize};

/// Что помощник сообщает в stdout. Всё, кроме `Progress`, — последнее сообщение.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HelperMessage {
    /// Доля готового от 0 до 1.
    Progress(f64),
    Finished,
    Cancelled,
    Failed(HelperFailure),
}

impl HelperMessage {
    pub(crate) const fn is_last(&self) -> bool {
        !matches!(self, Self::Progress(_))
    }
}

/// Почему помощник не доделал работу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HelperFailure {
    /// Отказал движок: слова подберёт тот, кто показывает.
    Engine(EngineRefusal),
    /// Причину назвал сам помощник: задание не разобрано, файла нет на месте, кодер не принял ключи.
    #[serde(untagged)]
    Told(String),
}

impl From<String> for HelperFailure {
    fn from(reason: String) -> Self {
        Self::Told(reason)
    }
}

impl From<&EngineError> for HelperFailure {
    fn from(error: &EngineError) -> Self {
        Self::Engine(error.into())
    }
}

/// Одна строка канала. Перевод строки внутри JSON всегда экранирован.
pub(crate) fn to_line(message: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(message)
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}
