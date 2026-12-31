//! Ветки проекта: что в них лежит, чем одна отличается от другой и как работу из одной принимают в другую.
//!
//! Здесь входы и выходы действий и чтений самой сессии: `variant.*` и `history.*`. Правят ветку как обычно: её номер стоит в
//! [`Place::variant`](crate::Place).
use crate::{
    ClientId, ConnectorId, EditMode, ObjectId, OperationId, Receipt, Revision, Unit, VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

impl VariantId {
    /// Главная ветка: она есть у всякого проекта, и убрать её нельзя.
    pub const MAIN: Self = Self(1);
}

/// Ветка проекта.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Variant {
    pub id: VariantId,
    /// `None` — это главная, или на названия нет права.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Из какой ветки она выросла и куда её принимают. `None` — это главная, или ту, откуда она выросла, спрашивающему не видно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<VariantId>,
    /// Коннектор, который её завёл. `None` — человек.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<ConnectorId>,
    /// Завёл ли её тот, кто спрашивает: такую он правит по праву `edit_own_variant`.
    pub is_yours: bool,
    pub revision: Revision,
    /// Есть ли в ней то, чего нет в файле. `None` — это ещё сверяют.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_unsaved: Option<bool>,
    /// Её ли сейчас показывает тот, кто спрашивает.
    pub is_chosen: bool,
}

/// Завести ветку.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MakeVariant {
    /// Как её назвать: от одного до 128 знаков.
    pub name: String,
    /// От какой ветки она растёт. Не названа — от главной.
    #[serde(default = "main_variant")]
    pub parent: VariantId,
    /// От какой её версии. `None` — от нынешней.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Revision>,
}

const fn main_variant() -> VariantId {
    VariantId::MAIN
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameVariant {
    pub variant: VariantId,
    /// От одного до 128 знаков.
    pub name: String,
    /// Версия, в которой ветку видели: номера веток в каждом проекте начинаются заново. Появилось в ней с тех пор новое —
    /// имя остаётся прежним, `variant.changed_since`.
    pub at: Revision,
}

/// Убрать ветку вместе с тем, чего из неё не приняли. Вернуть её нечем.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveVariant {
    pub variant: VariantId,
    /// Версия ветки, которую видели, когда решали: [`Variant::revision`]. Стала другой — в ветке есть то, чего не видели, и она
    /// остаётся. Номера веток в каждом проекте начинаются заново, поэтому по одному номеру убирать нельзя.
    pub at: Revision,
    /// Версия ветки, из которой эта выросла. Называют, когда убирают потому, что нужное из неё уже там: принятое могли
    /// отменить, и правки остались бы только здесь. Стала другой — ветка остаётся. `None` — убирают со всем, что в ней есть,
    /// где бы оно ни было.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into_at: Option<Revision>,
}

/// Действие над одной веткой, которое ничего в ней не меняет: показывать её.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OneVariant {
    pub variant: VariantId,
}

/// Чья это перемена в сравнении двух веток.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Обе поменяли это, и сойтись им нельзя.
    Dispute,
    /// Поменяли в сравниваемой ветке: это можно принять.
    Theirs,
    /// Поменяли в той, с которой сравнивают.
    Ours,
    /// Поменяли в обеих одинаково.
    Same,
}

/// С чем сравнить ветку, названную в месте чтения.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareVariants {
    /// `None` — с той, из которой она выросла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<VariantId>,
    /// В какой её версии. `None` — в нынешней. Её называет ответ, а следующие страницы и без просьбы о ней же.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with_at: Option<Revision>,
    /// Только такие перемены. Пусто — все.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<Side>,
}

/// Ветка в одной своей версии.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct VariantVersion {
    pub variant: VariantId,
    pub revision: Revision,
}

/// Чем одна ветка отличается от другой и какие именно их версии сравнили: пока считали, обе могли уйти вперёд.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Comparison {
    /// Которую сравнивали.
    pub theirs: VariantVersion,
    /// С которой.
    pub ours: VariantVersion,
    /// Споры первыми.
    pub differences: Vec<Difference>,
}

/// Одна часть, в которой ветки разошлись.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Difference {
    pub side: Side,
    pub unit: Unit,
    /// Имя объекта, каким его видит человек. `None` — своего имени у него нет, или на названия нет права.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Что было, когда ветки расходились. `None` — части или объекта тогда не было; то же и ниже.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Value>,
    /// Что сейчас в ветке, с которой сравнивают.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<Value>,
    /// Что в сравниваемой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theirs: Option<Value>,
    /// Правило документа, которое нарушили бы обе вместе. Имена те же, что у причин отказа.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// С чем спорит, если это не та же часть.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub because_of: Option<Unit>,
}

/// Часть чужой работы: объект со всем, что в нём поменяли, или одно его свойство.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    Object(ObjectId),
    Part(Unit),
}

/// Что из чужой работы берут.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    #[default]
    Everything,
    /// Только это и то, без чего оно не живёт.
    Only(Vec<Pick>),
    /// Всё, кроме этого и того, что без него не живёт.
    Except(Vec<Pick>),
}

/// Принять работу из одной ветки в другую: из выросшей в её родителя или свежее из родителя в выросшую.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AcceptWork {
    /// Чью работу берут.
    pub from: VariantId,
    /// Куда. `None` — туда, откуда `from` выросла.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<VariantId>,
    /// Версия `from`, на которую смотрели, когда решали: берут именно её, даже если ветка с тех пор ушла дальше. Без неё не
    /// принимают: номера веток в каждом проекте начинаются заново, и решённое об одной ветке легло бы на другую.
    pub at: Revision,
    #[serde(default)]
    pub choice: Choice,
    /// Споры, решённые в пользу этой работы: части, как их назвало сравнение. Без этого поверх сделанного в `into` ничего не
    /// ляжет. Решает владелец, а о своей ветке — и тот, кто её завёл. Где спора нет, не меняет ничего.
    ///
    /// Решают о том, что видели, поэтому вместе со спорами называют обе сравнённые версии: `at` и `into_at`. Поменяли спорное с
    /// тех пор ещё раз — это новый спор, и решать его снова.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prevails: Vec<Pick>,
    /// Версия `into`, на которую смотрели, когда решали споры. Без них не нужна.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into_at: Option<Revision>,
    #[serde(default)]
    pub mode: EditMode,
    /// Как назвать запись истории.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Часть, которую взяли или оставили не по просьбе.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Pulled {
    pub unit: Unit,
    /// Вместе с чем. `None` — без неё сломался бы сам документ.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<Unit>,
}

/// Работа принята: одной записью истории той ветки, куда её брали.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AcceptedWork {
    pub from: VariantId,
    pub into: VariantId,
    /// Версия `from`, из которой её взяли.
    pub at: Revision,
    pub receipt: Receipt,
    pub taken: Vec<Unit>,
    /// Взято сверх названного: без этого названное не живёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pulled: Vec<Pulled>,
    /// Брать это разрешали, но таким, как в работе, оно не стало: без оставленного не живёт или документ поправил его сам.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Pulled>,
    /// Что в `into` уступило: эти споры решили в пользу принятого. Отмена принятия всё вернёт.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overruled: Vec<Unit>,
}

/// Правка, которую помнит история ветки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PastEdit {
    /// Версия, которой она вышла в последний раз: сделали, отменили или повторили. По ней её и называют.
    pub revision: Revision,
    /// Кто её сделал. `None` — того клиента ядро уже не помнит.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientId>,
    /// Своя ли она тому, кто спрашивает.
    pub is_yours: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<OperationId>,
    /// Как она названа. `None` — на названия нет права.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Стоит ли она в документе. Нет — автор её отменил и ещё может вернуть.
    pub is_standing: bool,
    /// Из какой ветки эту работу приняли. `None` — её сделали здесь.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_variant: Option<VariantId>,
    /// Когда её сделали: секунды от начала 1970 года по часам программы. Отмена и повтор этого не меняют.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_at: Option<u64>,
    /// Что она сделала другим: самое заметное первым, каждый объект один раз. Названы не все, если их много.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<NamedObject>,
    /// Сколько их всего вместе с неназванными.
    #[serde(default)]
    pub touched_in_all: u64,
}

/// Объект и то, как его зовёт человек.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NamedObject {
    pub object: ObjectId,
    /// `None` — своего имени у него нет, или на названия нет права.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Сколько чужой работы отменить.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Одну эту правку.
    #[default]
    ThisEdit,
    /// Её и всё, что тот же автор сделал в этой ветке после неё.
    FromHereOn,
}

/// Отменить правку, кто бы её ни сделал. Чужую — только владелец.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevertWork {
    #[serde(default = "main_variant")]
    pub variant: VariantId,
    /// Которую: [`PastEdit::revision`].
    pub edit: Revision,
    #[serde(default)]
    pub reach: Reach,
    #[serde(default)]
    pub mode: EditMode,
}

/// Чужая работа отменена: одной записью истории того, кто отменял.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RevertedWork {
    pub variant: VariantId,
    /// Чьей она была.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientId>,
    pub receipt: Receipt,
    /// Операции, которые отменили, от последней к первой.
    pub undone: Vec<OperationId>,
}

/// Что стало с веткой.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VariantChange {
    Made,
    Renamed,
    Removed,
    /// Из неё приняли работу, вернули принятую или дали ей свежее: сравнивать её надо заново.
    Accepted,
}

/// Вход чтения, которому условия не нужны.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoInput {}

/// Схема входа действия или чтения из этого же файла: её отдают в списке возможностей.
pub fn input_schema<T: JsonSchema>() -> Value {
    let settings = schemars::generate::SchemaSettings::draft2020_12().for_deserialize();
    settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}

/// То же для ответа.
pub fn output_schema<T: JsonSchema>() -> Value {
    let settings = schemars::generate::SchemaSettings::draft2020_12().for_serialize();
    settings
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value()
}
