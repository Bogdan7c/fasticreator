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
