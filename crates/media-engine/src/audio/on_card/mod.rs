//! Граф звука на видеокарте.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `workshop`, `trial`, `failure` | Подготовка графа, проба чужого узла и понятные отказы |
//! | `settings` | Размеры блоков, сроки и политика опоздания |
//! | `places`, `slots`, `line` | Видеопамять, кольцо мест и отправка блока |
//! | `card`, `allowance`, `standby` | Видеокарта в работе, запас ожидания и процессорный эталон наготове |
//! | `run`, `history` | Граф внутри микшера: нарезка на блоки, прогрев, смена плана |
//! | `outlet`, `seam` | Выдача: каждый отсчёт один раз, стык без щелчка |
//! | `report` | Счётчики и записи журнала |
//!
//! Микшер видит только [`run::GraphRun`]: звук вошёл, звук вышел на том же месте. Готовят граф заранее, в
//! [`SoundWorkshop`], и на дорожку он попадает собранным: [`TrackGraph`].
mod allowance;
mod card;
mod failure;
mod history;
mod line;
mod outlet;
mod places;
mod report;
mod run;
mod seam;
mod settings;
mod slots;
mod standby;
mod trial;
mod workshop;

#[cfg(test)]
mod tests;

pub use failure::{FaultReason, GraphFailure, NodeFault};
pub use line::{PassRoute, SoundPlace, Store};
pub use report::GraphReport;
pub(super) use run::GraphRun;
pub use run::Urgency;
pub use settings::{FilePace, GraphSettings, LatePolicy, LivePace};
pub use trial::NodeTrial;
pub use workshop::{NodeShelf, PreparedGraph, SoundWorkshop, TrackGraph};
