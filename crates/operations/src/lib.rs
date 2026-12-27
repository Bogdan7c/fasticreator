//! Язык правок и чтений проекта.
mod blame;
mod commands;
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
pub mod wire;

pub use commands::{
    ClipOperation, Description, EffectOperation, GraphicOperation, GroupOperation, KeyOperation,
    LibraryOperation, MaskOperation, Operation, PhysicsOperation, RepeatOperation,
    TimelineOperation, TitleOperation,
};
pub use fault::Fault;
pub use language::{
    Aim, Probe, availability, capabilities, hide_content, probe, refusals_of, rights_of,
};
pub use names::Names;
pub use package::{Account, PackageFault, Performed, Report, Stage, perform, record, run};
pub use reads::{Answer, Query, Shelf, answer};
pub use refusals::{
    fault_of_gesture, fault_of_history, fault_of_numbers, fault_of_place, fault_of_waiting,
};
pub use report::{
    CONSEQUENCES, field_path, object_name, place_name, place_of, property_path, touched_between,
};
