//! Работы, которых человек ждёт: что о них показывает окно.
use crate::session::works::Counted;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct AwaitedWork {
    /// Которая это просьба: по этому номеру её и останавливают.
    pub number: AwaitedNumber,
    /// Чем она занята: «Balancing sound».
    pub doing: &'static str,
    pub stage: WorkStage,
    /// Сколько работ заказа уже кончилось. `None` — она одна.
    pub counted: Option<Counted>,
    /// Сколько прошло с просьбы. Сделанное сразу мелькать в полосе не должно.
    pub age: Duration,
}

/// Чьим номером названа просьба.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AwaitedNumber {
    /// Работа, которую заказало окно.
    Order(u64),
    /// Отрезок, который ждёт места или масок: работы за ним сейчас нет, а просьба жива.
    Range(u64),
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
    /// Кеш полон, и продолжат, когда в нём появится место.
    LacksRoom,
    /// Продолжат, когда будут готовы маски.
    LacksMasks,
    /// Велено остановиться, но место ещё занято.
    Stopping,
}
