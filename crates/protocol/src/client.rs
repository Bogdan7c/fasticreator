//! Кто сейчас работает с проектом.
use crate::{ClientId, ClientName, ConnectorId, EventNumber, Grant, Refusal, RuledRight};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Каким путём клиент пришёл.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ClientKind {
    /// Окно редактора.
    Window,
    /// Сценарий внутри редактора.
    Script,
    /// Программа на этом же компьютере.
    Program,
    /// Клиент из сети или браузера.
    Web,
}

/// Подключение глазами владельца.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Participant {
    pub id: ClientId,
    pub name: ClientName,
    pub kind: ClientKind,
    /// `None` — сам владелец.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connector: Option<ConnectorId>,
    /// `false` — связь оборвалась, и ядро ещё ждёт его обратно.
    pub is_here: bool,
    pub grants: Vec<Grant>,
    /// Что владелец решил о нём самом. `grants` это уже учитывают.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuledRight>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<RefusalNote>,
}

/// В чём клиенту отказали. Одинаковые отказы не повторяются, а считаются.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RefusalNote {
    pub refusal: Arc<Refusal>,
    pub times: u64,
    /// Последнее событие к тому моменту, когда так отказали в последний раз.
    pub last: EventNumber,
}
