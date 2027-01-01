//! Язык, на котором с ядром говорит любой клиент.
//!
//! Клиент шлёт [`Request`], ядро отвечает [`ServerMessage`]. Правки идут пакетом ([`Edit`]): он проверяется и
//! применяется целиком. Что ядро умеет, рассказывает [`Capability`]: список приходит от ядра, а не
//! переписан сюда. Поэтому новая функция редактора не меняет этот крейт.
//!
//! Три разных «готово» не сливаются: правка подтверждена ([`Receipt`]), работа закончена
//! ([`JobState::Done`]), кадр показан ([`Shown`]).
mod bytes;
mod capability;
mod client;
mod edit;
mod event;
mod ids;
mod job;
mod knock;
pub mod lines;
mod message;
mod refusal;
mod resource;
mod rights;
mod shelf;
mod variant;
pub mod window;

pub use bytes::Bytes;
pub use capability::{ActsOn, Availability, Capability, CapabilityKind, HistoryEffect};
pub use client::{ClientKind, Participant, RefusalNote};
pub use edit::{Change, Command, Consequence, Edit, EditMode, Named, Preview, Receipt, Touched};
pub use event::{Event, EventBody, Topic};
pub use ids::{
    BadObjectId, ClientId, ClientName, ConnectorId, EventNumber, FormatId, GestureId, JobId,
    LookId, ObjectId, ObjectKind, OperationId, OutOfRange, Place, ProjectId, QuestionId, RequestId,
    ResourceId, Revision, Sequence, SessionId, VariantId, WorkVersion,
};
pub use job::{InputVersions, Job, JobCost, JobInput, JobLimits, JobState, Priority};
pub use knock::{BadSecret, Knock, Secret};
pub use message::{
    Action, Ask, ClientMessage, DocumentState, FileState, Gap, GestureStep, Greeting, Limits,
    OpenGesture, Page, PageOf, PlaybackOf, ProjectOpened, ProjectSaved, Read, Renaming, Request,
    Resume, ServerMessage, Situation, Subscribe, Told, VERSION, Version, Welcome,
};
pub use refusal::{Conflict, Dispute, Refusal, RefusalCode, Unit, Written};
pub use resource::{ColorMeaning, CopyCost, Delivery, Lease, ResourceShape, Shown};
pub use rights::{ClientRule, Decision, Grant, Question, Right, RuledRight, Scope};
pub use shelf::{ShelfItem, ShelfName};
pub use variant::{
    AcceptWork, AcceptedWork, Choice, CompareVariants, Comparison, Difference, MakeVariant,
    NamedObject, NoInput, OneVariant, PastEdit, Pick, Pulled, Reach, RemoveVariant, RenameVariant,
    RevertWork, RevertedWork, Side, Variant, VariantChange, VariantVersion, input_schema,
    output_schema,
};

pub use serde_json::Value;

/// Схема сообщений в обе стороны. Лежит в репозитории, и перемена языка видна в ней как разница.
pub fn schema() -> Value {
    use schemars::generate::SchemaSettings;
    let to_kernel = SchemaSettings::draft2020_12().for_deserialize();
    let to_client = SchemaSettings::draft2020_12().for_serialize();
    let to_kernel = to_kernel.into_generator();
    let to_client = to_client.into_generator();
    serde_json::json!({
        "version": VERSION,
        "to_kernel": to_kernel.into_root_schema_for::<ClientMessage>(),
        "to_client": to_client.into_root_schema_for::<ServerMessage>(),
    })
}
