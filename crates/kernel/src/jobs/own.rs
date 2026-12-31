//! Работа глазами того, кто завёл её сам: программа, а не клиент.
use super::run::{Signal, StopFlag};
use protocol::{JobId, JobState, Refusal};
use std::sync::Arc;

/// Чем кончилась работа. Посчитанного здесь нет: оно может быть большим, а программа и так получает его от службы.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Done,
    /// Считали по прежнему.
    Outdated,
    Cancelled,
    Failed(Refusal),
}

impl Ending {
    pub(super) fn of(state: &JobState) -> Option<Self> {
        match state {
            JobState::Done { .. } => Some(Self::Done),
            JobState::Outdated => Some(Self::Outdated),
            JobState::Cancelled => Some(Self::Cancelled),
            JobState::Failed { refusal } => Some(Self::Failed(refusal.clone())),
            _ => None,
        }
    }
}

/// Работа, которую программа завела сама. Чем она кончилась, помнит она, а не список кончившихся: из него её могли вытеснить раньше, чем о ней спросят, и
/// неудачу приняли бы за то, чего ещё не пробовали.
#[derive(Clone, Debug)]
pub struct OwnJob {
    id: JobId,
    signal: Arc<Signal>,
}

impl OwnJob {
    pub(crate) fn of(id: JobId, stop: &StopFlag) -> Self {
        let signal = Arc::clone(&stop.0);
        Self { id, signal }
    }

    pub fn id(&self) -> JobId {
        self.id
    }

    /// `None` — ещё не кончилась.
    pub fn ending(&self) -> Option<&Ending> {
        self.signal.ending()
    }
}
