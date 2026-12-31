//! Работы, которых человек ждёт: что о них показывает окно.
use crate::session::works::Counted;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct AwaitedWork {
    /// Которая это просьба окна: по этому номеру её и останавливают.
    pub number: u64,
    /// Чем она занята: «Balancing sound».
    pub doing: &'static str,
    pub stage: WorkStage,
    /// Сколько работ заказа уже кончилось. `None` — она одна.
    pub counted: Option<Counted>,
    /// Сколько прошло с просьбы. Сделанное сразу мелькать в полосе не должно.
    pub age: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkStage {
    /// Очередь ещё не дошла.
    Waiting {
        /// Чья работа заняла место, если она чужая.
        behind: Option<String>,
    },
    Underway {
        /// Доля от нуля до единицы. `None` — сколько осталось, неизвестно.
        share: Option<f32>,
    },
    /// Уступила место показу.
    Paused,
    /// Велено остановиться, но место ещё занято.
    Stopping,
}
