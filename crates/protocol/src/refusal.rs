//! Отказ — данные, а не фраза: клиент разбирает код и поля, а слова для человека подбирает адаптер.
use crate::{ObjectId, Revision, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefusalCode {
    /// Сообщение не разобралось или значение не того вида.
    Malformed,
    /// Стороны говорят на разных версиях языка.
    Incompatible,
    /// Такой операции нет.
    UnknownOperation,
    /// Объекта, файла или работы нет.
    NotFound,
    /// Значение вне допустимого.
    OutOfRange,
    /// Правило документа не даёт этого сделать: дорожка заперта, место занято, склейки нет.
    NotAllowedHere,
    /// Прочитанное или записываемое изменил кто-то другой.
    Conflict,
    /// Нужный ответ службы ещё не посчитан.
    NotReady,
    /// Права на это нет.
    Forbidden,
    /// Право есть, но владелец просил спрашивать, и ответа ещё нет.
    NeedsConfirmation,
    /// Тот же ключ повтора пришёл с другим содержимым.
    OperationMismatch,
    /// Ключ повтора слишком старый: применена ли операция, неизвестно. Состояние надо перечитать.
    OutcomeUnknown,
    /// Очередь или предел клиента исчерпаны.
    Busy,
    /// Устройства, кодера или модели на этой машине нет.
    Unavailable,
    /// Работу отменили.
    Cancelled,
    /// Диск, сеть или видеокарта подвели.
    Failed,
}

/// Два изменения одного и того же.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Conflict {
    pub object: ObjectId,
    /// Свойство объекта. `None` — спор о самом объекте: один его убрал, другой изменил.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    /// Значение в общей версии. `None` — свойства или объекта тогда не было; то же и ниже.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed: Option<Value>,
    /// Версия, в которой это изменили последними.
    pub changed_at: Revision,
}

/// Отказ возвращают из каждой функции ядра, поэтому он держится меньше 128 байт: имена лежат в `Box<str>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    pub code: RefusalCode,
    /// Постоянное имя причины внутри кода: «track.locked», «clip.too_short».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Box<str>>,
    /// Которая команда пакета отказала, с нуля.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<Box<ObjectId>>,
    /// Поле входа, в котором дело: «keys[2].at».
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<Box<str>>,
    /// Числа и имена к причине: предел, занятый отрезок, допустимые значения.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub details: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    /// Какого права не хватило.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_right: Option<Right>,
}

impl Refusal {
    pub fn new(code: RefusalCode) -> Self {
        Self {
            code,
            reason: None,
            command: None,
            object: None,
            field: None,
            details: BTreeMap::new(),
            conflicts: Vec::new(),
            missing_right: None,
        }
    }

    pub fn because(mut self, reason: impl Into<Box<str>>) -> Self {
        self.reason = Some(reason.into());
        self
    }

    pub fn about(mut self, object: ObjectId) -> Self {
        self.object = Some(Box::new(object));
        self
    }

    pub fn in_field(mut self, field: impl Into<Box<str>>) -> Self {
        self.field = Some(field.into());
        self
    }

    pub fn with(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.details.insert(name.into(), value.into());
        self
    }

    /// Имеет ли смысл прислать то же самое ещё раз, ничего не меняя.
    pub const fn may_retry(&self) -> bool {
        matches!(
            self.code,
            RefusalCode::NotReady | RefusalCode::Busy | RefusalCode::NeedsConfirmation
        )
    }
}
