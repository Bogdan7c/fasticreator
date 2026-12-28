//! Описание канала: сообщения в обе стороны, действия самой сессии и причины отказов. Язык правок и чтений описан рядом,
//! в `docs/core/language.json`, а этим описанием пользуется тот, кто пишет клиента.
use crate::{own_actions, reasons};
use serde_json::json;

/// Текст, который лежит в `docs/core/protocol.json`: его сверяет `cargo xtask language`.
pub fn description_text() -> String {
    operations::language::printed(&json!({
        "about": "Сообщения ядра и чужого клиента. Файл собран из кода: cargo xtask language --write.",
        "messages": protocol::schema(),
        "actions": own_actions(),
        "reasons": reasons::dictionary(),
    }))
}
