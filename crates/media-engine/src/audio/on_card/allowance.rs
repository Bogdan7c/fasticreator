//! Сколько поток звука ещё вправе ждать видеокарту.
//!
//! Срока у отдельного блока мало: если опаздывает каждый, каждый забирает свой срок целиком, и звук готовится
//! медленнее, чем играет. Поэтому запас ожидания общий. Ожидание его тратит, а возвращает только сыгранный звук, и
//! то не весь: остальное время нужно самому сведению.
use super::settings::LivePace;
use std::time::Duration;

/// Слышит ли уже человек этот звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// Прогрев и первый блок: человек только нажал на пуск.
    Starting,
    Playing,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Allowance {
    pace: LivePace,
    starting: Duration,
    playing: Duration,
}

impl Allowance {
    pub(super) const fn new(pace: LivePace) -> Self {
        Self {
            pace,
            starting: pace.start_patience,
            playing: pace.patience,
        }
    }

    pub(super) const fn left(&self, stage: Stage) -> Duration {
        match stage {
            Stage::Starting => self.starting,
            Stage::Playing => self.playing,
        }
    }

    pub(super) const fn spend(&mut self, stage: Stage, waited: Duration) {
        let left = match stage {
            Stage::Starting => &mut self.starting,
            Stage::Playing => &mut self.playing,
        };
        *left = left.saturating_sub(waited);
    }

    /// Сыграно ещё столько звука.
    pub(super) fn earn(&mut self, sounded: Duration) {
        let earned = sounded.mul_f32(self.pace.waiting_share);
        self.playing = (self.playing + earned).min(self.pace.patience);
    }
}
