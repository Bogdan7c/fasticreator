//! Язык правок и чтений проекта.
mod blame;
mod commands;
#[cfg(feature = "test-support")]
#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "это часть проверок"
)]
pub mod demo;
mod fault;
pub mod language;
mod names;
mod package;
mod printing;
mod reading;
pub mod reads;
pub mod reasons;
mod refusals;
mod report;
mod told;
mod unborn;
mod units;
pub mod wire;

pub use commands::{
    ClipOperation, Description, EffectOperation, GraphicOperation, GroupOperation, KeyOperation,
    LibraryOperation, MaskOperation, Operation, PhysicsOperation, RepeatOperation,
    TimelineOperation, TitleOperation,
};
pub use fault::Fault;
pub use language::{
    Access, Aim, HIDDEN, Probe, access_of, availability, capabilities, hide_content, probe,
    refusals_of, rights_of, settle_files,
};
pub use names::Names;
pub use package::{
    Account, PackageFault, Performed, Report, Stage, label_of, perform, record, run,
};
pub use printing::value_of;
pub use reads::{Answer, Query, Shelf, answer, page_of, title_of};
pub use refusals::{
    fault_of_gesture, fault_of_history, fault_of_numbers, fault_of_place, fault_of_waiting,
};
pub use report::{
    CONSEQUENCES, field_path, object_name, place_name, place_of, property_path, touched_between,
};
pub use told::objects_changed;
pub use unborn::Unborn;
pub use units::{Content, unit_name, unit_of, value_of_unit};
pub use wire::ids::object_of;
