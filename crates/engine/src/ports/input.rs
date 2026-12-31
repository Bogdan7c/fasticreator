//! Входы ресурсов, действий и чтений: схема выводится из того же типа, которым вход разбирают. Этим же пользуются порты самой
//! программы и службы сессии.
use crate::{
    model::{media::MediaSource, project::Project},
    refusal::EngineRefusal,
};
use kernel::reasons;
use media_engine::error::EngineError;
use operations::{
    Fault, Names,
    wire::{Around, Wire, ids::Numbered as _},
};
use protocol::{Page, Refusal, RefusalCode, Value};
use schemars::{JsonSchema, generate::SchemaSettings};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::path::Path;

/// Под каким именем в отказе лежит номер исходника, о котором он.
const MEDIA: &str = "media";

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

/// С какого места продолжать список, который листают по номерам.
pub(super) fn after(page: Option<&Page>) -> Result<Option<u64>, Refusal> {
    let place = page.and_then(|page| page.after.as_deref());
    let broken = |_| {
        Refusal::new(RefusalCode::Malformed)
            .because(reasons::MESSAGE_MALFORMED)
            .in_field("after")
    };
    place.map(|place| place.parse().map_err(broken)).transpose()
}

/// Созданного в этом же пакете у чтений не бывает.
pub fn no_names() -> Names {
    Names::default()
}

/// Отказ движка. Имён файлов в нём нет: права на содержимое у просившего может не быть.
pub fn engine_failed(error: &EngineError) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED);
    refusal.with("why", EngineRefusal::from(error).name())
}

/// То же о монтаже `document`: рядом лежит номер исходника, с которым беда. Имени не называют и здесь, а у кого проект открыт, тот узнает его
/// по номеру.
pub fn engine_failed_in(document: &Project, error: &EngineError) -> Refusal {
    let refusal = engine_failed(error);
    let is_own = |own: &&MediaSource| {
        let path = own.asset_path().map(Path::new);
        path.is_some() && path == error.source_file()
    };
    let source = document.media_sources().iter().find(is_own);
    match source {
        Some(source) => refusal.with(MEDIA, source.id().name()),
        None => refusal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        time::{TICKS_PER_SECOND, Time},
    };
    use document::test_support::DirectEdits as _;

    /// Отказ говорит, который из исходников подвёл, но ни имени, ни пути не выдаёт. О файле не из проекта сказать нечего.
    #[test]
    fn a_failure_points_at_the_source_without_naming_it() {
        let mut document = Project::new(Default::default());
        let length = Time::from_ticks(TICKS_PER_SECOND);
        let spec = MediaSourceSpec::new("secret.wav", MediaStreams::only(MediaKind::Audio), length);
        let media = document
            .add_source(spec.with_path("/films/secret.wav"))
            .unwrap();
        let told = |path: &str| {
            let error = EngineError::Open {
                path: path.into(),
                reason: "corrupt header".to_owned(),
            };
            engine_failed_in(&document, &error)
        };
        let refusal = told("/films/secret.wav");
        assert_eq!(refusal.details[MEDIA], media.name());
        assert_eq!(refusal.details["why"], "cannot_open");
        assert!(!format!("{refusal:?}").contains("secret"));
        assert!(!told("/cache/clean.wav").details.contains_key(MEDIA));
    }
}
