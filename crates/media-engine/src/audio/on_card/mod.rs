//! Граф звука на видеокарте.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `workshop`, `trial`, `failure` | Подготовка графа, проба чужого узла и понятные отказы |
//! | `settings` | Размеры блоков, сроки и политика опоздания |
//! | `places`, `slots`, `line` | Видеопамять, кольцо мест и запись блока |
//! | `convoy` | Одна отправка на блоки всех графов |
//! | `listener`, `allowance` | Кто ждёт звук и общий на всё сведение запас времени |
//! | `card`, `walk`, `speed` | Видеокарта в работе: точный и короткий ход, скорость и куски прогрева |
//! | `standby` | Процессорный эталон наготове |
//! | `run`, `history`, `warmth` | Граф внутри микшера: нарезка на блоки, глубина прогрева, смена плана |
//! | `outlet`, `seam` | Выдача: каждый отсчёт один раз, стык без щелчка |
//! | `report` | Счётчики и записи журнала |
//!
//! Микшер видит только [`run::GraphRun`]: звук вошёл, звук вышел на том же месте. Готовят граф заранее, в
//! [`SoundWorkshop`], и на дорожку он попадает собранным: [`TrackGraph`].
mod allowance;
mod card;
mod convoy;
mod failure;
mod history;
mod line;
mod listener;
mod outlet;
mod places;
mod report;
mod run;
mod seam;
mod settings;
mod slots;
mod snapshots;
mod speed;
mod standby;
mod trial;
mod walk;
mod warmth;
mod workshop;

#[cfg(test)]
mod tests;

pub(super) use convoy::Departure;
pub(crate) use convoy::Tidiness;
pub use failure::{FaultReason, GraphFailure, NodeFault};
pub use line::{PassRole, PassRoute, SoundPlace, Store};
pub(super) use listener::Listener;
pub use listener::Urgency;
pub use report::GraphReport;
pub(super) use run::{GraphRun, Start};
pub use settings::{FilePace, GraphSettings, LatePolicy, LivePace};
pub use trial::NodeTrial;
pub use workshop::{NodeShelf, PreparedGraph, SoundWorkshop, TrackGraph};
