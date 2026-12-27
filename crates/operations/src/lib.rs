//! Язык правок и чтений проекта.
mod commands;
mod fault;
mod names;
mod package;
mod printing;
mod reading;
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
pub use names::Names;
pub use package::{Performed, Stage, perform, record};
pub use refusals::{
    fault_of_gesture, fault_of_history, fault_of_numbers, fault_of_place, fault_of_waiting,
};
pub use report::{CONSEQUENCES, object_name, place_name, place_of, property_path, touched_between};
