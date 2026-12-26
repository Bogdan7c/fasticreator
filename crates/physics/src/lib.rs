//! Физика тел на видеокарте.
//!
//! Мир — это формы ([`Form`]), тела ([`Body`]) и запись каждого шага ([`Step`]): сила тяжести, ветер, где стоят те
//! тела, которые ведёт анимация. Шагов шестьдесят в секунду, какая бы частота ни была у ролика. Состояние тела —
//! только место и скорость, поэтому считать можно с любого шага, для которого оно известно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `form` | Контур: масса, точки края и сетка поля расстояний |
//! | `world` | Записи, которыми обмениваются с видеокартой |
//! | `solver` | Буферы, конвейеры и отправка шагов |
mod form;
mod solver;
mod world;

pub use form::{Form, Outline};
pub use solver::{Batch, Solver};
pub use world::{
    Body, Edges, Force, Hit, Hold, Living, MOST_FORCES, Moment, Motion, Push, Release, State, Step,
    Turns,
};

/// Шагов расчёта в секунду. То же число — `DT` в `solids.wgsl`.
pub const STEPS_PER_SECOND: u32 = 60;

#[derive(Debug, thiserror::Error)]
pub enum PhysicsError {
    #[error(transparent)]
    Gpu(#[from] gpu::GpuError),
    /// Записи шагов не подходят к миру, для которого собран расчёт.
    #[error("{0}")]
    Mismatch(String),
}

pub type Result<T> = std::result::Result<T, PhysicsError>;
