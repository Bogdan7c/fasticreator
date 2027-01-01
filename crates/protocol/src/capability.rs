//! Описание одной возможности ядра. Список собирает ядро из тех же типов, которыми исполняет.
use crate::{Refusal, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityKind {
    /// Меняет документ, едет в пакете правки.
    Command,
    /// Только читает.
    Query,
    /// Делает что-то вне документа: открывает, проигрывает, меняет настройку.
    Action,
    /// Заводит долгую работу.
    Job,
    /// Отдаёт на время кадр, звук или буфер: просьба `acquire`.
    Resource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryEffect {
    None,
    OneStep,
}

/// На что действует возможность. По этому решают, где спрашивать её права.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActsOn {
    /// На одну ветку: ту, что названа входом или местом, а не названа — ту, которую клиент показывает. В своей ветке вместо
    /// `edit_directly` хватает `edit_own_variant`.
    OneVariant,
    /// На весь проект со всеми ветками или на саму программу. Права нужны на всё сразу: ни своя ветка, ни право, выданное на
    /// одну из них, здесь не годятся.
    Whole,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Capability {
    /// Постоянное имя по смыслу: «clip.speed.set». Подписи кнопок и места в меню в нём нет.
    pub id: String,
    pub kind: CapabilityKind,
    /// Одна фраза для того, кто видит список впервые.
    pub summary: String,
    /// JSON Schema входа и выхода: типы, единицы, пределы, умолчания.
    pub input: Value,
    pub output: Value,
    pub rights: Vec<Right>,
    /// Права, которых сверх `rights` потребует то, что названо во входе: файл по пути, свой код, инженерная настройка. Какое из них
    /// понадобится, решает сам вход, а отказ называет недостающее.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rights_by_input: Vec<Right>,
    /// Называют всегда: умолчания у этого нет, и забыть о нём новая возможность не может.
    pub acts_on: ActsOn,
    pub history: HistoryEffect,
    pub can_cancel: bool,
    /// Постоянные имена причин отказа.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refusals: Vec<String>,
}

/// Можно ли это сделать прямо сейчас. Считается тем же путём, что и само действие.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Ready,
    Refused(Refusal),
}
