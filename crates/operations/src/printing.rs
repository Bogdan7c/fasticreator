//! Значения языка в JSON.
use serde::Serialize;
use serde_json::Value;

/// Переводит значение в JSON через текст.
///
/// `to_value` расширил бы число одинарной точности до двойной, и 0.1 стало бы 0.10000000149011612. Текст хранит самую
/// короткую запись, из которой выходит то же самое число.
pub(crate) fn value_of(value: &impl Serialize) -> Value {
    let text = serde_json::to_string(value);
    // Отказать здесь может только таблица с нетекстовыми ключами, а таких типов в языке нет.
    let value = text.and_then(|text| serde_json::from_str(&text));
    value.unwrap_or(Value::Null)
}
