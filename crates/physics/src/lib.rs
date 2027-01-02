//! Физика тел на видеокарте.
//!
//! Мир — это формы ([`Form`]), тела ([`Body`]), связи ([`Tie`]) и запись каждого шага ([`Step`]): сила тяжести, ветер, где стоят те
//! тела, которые ведёт анимация. Шагов шестьдесят в секунду, какая бы частота ни была у ролика. Состояние тела —
//! только место и скорость, поэтому считать можно с любого шага, для которого оно известно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `form` | Контур: масса, точки края и сетка поля расстояний |
//! | `profile` | Облик формы числами: непохожую отсеивает сразу |
//! | `contour` | Край формы целиком: та же ли она на другой видеокарте |
//! | `world` | Записи, которыми обмениваются с видеокартой |
//! | `tie` | Связи и куски из узелков: верёвка, ткань, мягкое, пружина, шарнир, мотор |
//! | `solver` | Буферы, конвейеры и отправка шагов |
//! | `shatter` | Разрушение: предмет, который бьётся, его осколки и проходы резки |
//! | `matter` | Вещество: вода, желе, снег, песок — крупинки, которые толкаются с телами |
//! | `gas` | Дым и огонь: воздух на сетке, который обтекает тела |
//! | `near` | Какие тела рядом с каждым местом сетки: общее у вещества и газа |
//! | `pond` | Круги на воде: сетка высот, берега и волна от тел |
//! | `reel` | Посчитанное в видеопамяти: лента мест и снимки состояния |
//!
//! Состояние тел процессор не видит: расчёт продолжает с того, что лежит на карте, а наружу выходят удары и записи
//! немногих названных тел.
mod contour;
mod form;
mod gas;
mod matter;
mod near;
mod pond;
mod profile;
mod reel;
mod shatter;
mod solver;
mod tie;
mod world;

pub use contour::Contour;
pub use form::{Form, Outline};
pub use gas::{Air, Gas, GasSource};
pub use matter::{Basin, Build, GRAINS_IN_CELL, Laid, Source, Stuff};
pub use pond::{Banks, Drops, Pond, Ripples};
pub use profile::Profile;
pub use reel::{Pick, Reel, ReelShape, Snapshot, pick};
pub use shatter::{Brittle, CELL_RECORDS, Grain, MOST_SHARDS};
pub use solver::{Batch, Knock, News, Programs, Setup, Solver};
pub use tie::{Bond, End, Holds, MOST_OWN_TIES, Piece, PieceKind, Tie, TieKind};
pub use world::{
    Body, Depth, Edges, Force, Fragile, Hit, Hold, Knot, Living, MOST_FORCES, Moment, Motion,
    Pinned, Push, Release, State, Step, Turns,
};

/// Каким решателем посчитано. Растёт, когда ответ на те же входы становится другим: файл с прежним ответом тогда не затирают новым.
pub const SOLVER: u32 = 1;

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
