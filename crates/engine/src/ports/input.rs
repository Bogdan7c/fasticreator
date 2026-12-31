//! Входы ресурсов, действий и чтений: схема выводится из того же типа, которым вход разбирают. Этим же пользуются и порты самой
//! программы.
use crate::refusal::EngineRefusal;
use kernel::reasons;
use media_engine::error::EngineError;
use operations::{Fault, Names, wire::Around, wire::Wire};
use protocol::{Refusal, RefusalCode, Value};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::de::DeserializeOwned;
use serde_json::json;

/// Схема входа без ссылок: читать её можно с любого места.
pub fn schema_of<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().for_deserialize();
    let settings = settings.with(|settings| settings.inline_subschemas = true);
    let mut schema = settings.into_generator().into_root_schema_for::<T>();
    schema.remove("$schema");
    schema.remove("title");
    schema.to_value()
}

/// Схема ответа: слова, которыми он говорит, описаны в ней же.
pub(super) fn answer_schema_of<T: JsonSchema>() -> Value {
    let settings = SchemaSettings::draft2020_12().for_serialize();
    let settings = settings.with(|settings| settings.inline_subschemas = true);
    let mut schema = settings.into_generator().into_root_schema_for::<T>();
    schema.remove("$schema");
    schema.remove("title");
    schema.to_value()
}

/// Вход без условий можно не присылать.
pub fn read<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    let nothing = json!({});
    let input = if input.is_null() { &nothing } else { input };
    T::deserialize(input).map_err(|error| {
        let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
        refusal.in_field("input").with("why", error.to_string())
    })
}

/// Значение поля `field` словами документа: момент, клип, правка.
pub fn field<T: Wire>(value: T, around: &Around<'_>, field: &str) -> Result<T::Model, Refusal> {
    let read = value.read(around);
    read.map_err(|fault: Fault| Refusal::from(fault).in_field(field))
}

/// Созданного в этом же пакете у чтений не бывает.
pub fn no_names() -> Names {
    Names::default()
}

/// Отказ движка. Имён файлов в нём нет: права на содержимое у просившего может не быть.
pub(super) fn engine_failed(error: &EngineError) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
    refusal.with("why", EngineRefusal::from(error).name())
}
