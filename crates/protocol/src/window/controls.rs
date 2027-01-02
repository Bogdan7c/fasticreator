//! Где в окне управление, которым делают действие языка: какой панелью и чем, а если его не видно — почему.
//!
//! Это для человека, которому помогают, и для помощника. Править проект через панели незачем: действие исполняют по имени, а новая раскладка панели переставит.
use crate::{ObjectId, Refusal};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Какое управление ищут.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindControls {
    /// Имя действия: `clip.set_look`.
    pub operation: String,
    /// О ком. Не названо — о ком угодно.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<ObjectId>,
    /// В какой панели: `inspector/video`. Не названо — в любой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

/// Где этим действием занимаются в окне.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FoundControls {
    /// Что видно прямо сейчас. Пусто — почему, сказано в `hidden`.
    pub shown: Vec<ShownControl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<HiddenControls>,
}

/// Управление на экране.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShownControl {
    /// Панель и её раздел: `inspector/video`, `library/effects`, `timeline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    /// Как оно подписано. Подпись бывает и чужим словом: именем клипа. Поэтому без права `read_content` её нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub kind: ControlKind,
    /// О ком оно, ближние первыми.
    pub objects: Vec<ObjectId>,
    /// Нажать на него сейчас можно. Почему нельзя, говорит `availability` этого же действия.
    pub is_enabled: bool,
}

/// Чем действуют.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    Button,
    Switch,
    List,
    Slider,
    Number,
    Text,
    /// Место, где действуют рукой: клип на дорожке, ручка на кадре.
    Area,
}

/// Управления нет на экране.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HiddenControls {
    /// Почему. Причины те же, что у недоступности: ничего не выделено, дорожка закрыта. `window.control_hidden` — сделать это можно, но раздел закрыт или свёрнут.
    pub because: Refusal,
    /// В каких панелях оно бывает. Пусто — в окне его нет вовсе.
    pub panels: Vec<String>,
}
