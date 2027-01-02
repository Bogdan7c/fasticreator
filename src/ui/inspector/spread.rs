//! Что просят положить на выделенные из меню Animate. Кому достанется, решает приложение: о пропавших файлах и о словах
//! для человека знает только оно.
use crate::{
    editor::PhysicsEdit,
    model::{ids::ClipId, motion::MotionKind, physics::PhysicsRole},
};

#[derive(Debug, Clone)]
pub enum SpreadRequest {
    /// Что на какой клип: у букв и картинки ручки одного движения разные.
    Motion(Vec<(ClipId, MotionKind)>),
    Physics {
        role: PhysicsRole,
        /// Клипам без тела его добавляют, а с телом меняют его роль.
        edits: Vec<(ClipId, PhysicsEdit)>,
    },
}
