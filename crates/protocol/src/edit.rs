//! Правка документа: пакет команд, который применяется целиком или не применяется вовсе.
use crate::{GestureId, ObjectId, OperationId, Place, Revision, Unit};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Одна команда пакета.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Command {
    /// Имя операции из списка возможностей.
    pub op: String,
    /// Вход по схеме операции. Вместо номера объекта можно написать `{"$created": "имя"}`: это то, что
    /// создала более ранняя команда этого же пакета.
    #[serde(default)]
    pub input: Value,
    /// Имя созданного для следующих команд пакета: им зовут всё, что создала команда.
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub created_as: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditMode {
    #[default]
    Apply,
    /// Тот же путь до конца, но без последствий: ответ расскажет, что изменилось бы.
    DryRun,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub operation: OperationId,
    pub place: Place,
    /// Версия, по которой клиент принимал решение. Чужие правки после неё не помеха, пока не касаются
    /// прочитанного и записываемого.
    pub expected: Revision,
    /// На чём клиент построил решение, хотя сама правка этого не трогает: «выключаю X, потому что Y включён». Другой
    /// изменил это после `expected` — правка не пройдёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<Unit>,
    pub commands: Vec<Command>,
    #[serde(default)]
    pub mode: EditMode,
    /// Как назвать запись истории. `None` — ядро назовёт её по командам.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Created,
    Changed,
    Removed,
}

/// Объект, который стал другим. Список считается сравнением документов, а не со слов команды.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Touched {
    pub object: ObjectId,
    /// Монтаж, вид и формат, к которым относится перемена: один клип в двух видах графики — это разные настройки.
    /// У того, что ни в одном монтаже не стоит (файлы, таблицы, сам проект), — главный монтаж.
    pub place: Place,
    pub change: Change,
    /// Изменённые свойства. Пусто у созданного и удалённого. Имя — путь внутри чтения этого объекта: «fades»,
    /// «look.opacity» (постоянное значение ручки), «animation.opacity» (её ключи или то, кто её ведёт).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<String>,
}

/// То, чего команда прямо не просила: убралась опустевшая дорожка, проект принял частоту первого видео.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Consequence {
    /// Постоянное имя последствия: «track.removed_when_empty».
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectId>,
}

/// Правка подтверждена. На экране её при этом может ещё не быть.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Receipt {
    pub operation: OperationId,
    /// Версия после правки. У пробного прогона — версия, от которой он считался.
    pub revision: Revision,
    pub mode: EditMode,
    /// Созданное, по именам из `as` и без имён, по порядку команд.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created: Vec<Named>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<Touched>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consequences: Vec<Consequence>,
    /// Правка пришла из повтора: применена она была раньше.
    #[serde(default)]
    pub repeated: bool,
    /// Жест, который эта правка закончила.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gesture: Option<GestureId>,
}

/// Проба жеста: что стало бы другим. Созданное названо именами вроде «clip:new-1»: номера оно получит, когда жест
/// подтвердят.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Preview {
    pub gesture: GestureId,
    /// Номер показанной пробы: его и подтверждают. Ноль — показывать ещё нечего.
    pub number: u64,
    /// Версия, поверх которой она лежит.
    pub revision: Revision,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created: Vec<Named>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<Touched>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub consequences: Vec<Consequence>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Named {
    #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub object: ObjectId,
}
