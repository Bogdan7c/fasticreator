//! Адаптация существующих donor receipts и retained JoinHandle. Никакого
//! собственного shutdown timeout или «успеха» по исчезновению канала.
use super::*;
use player_core::{InstalledMediaReleaseReceipt, PlayerWorker, PlayerWorkerShutdownDeadline};
use std::time::Instant;

/// Встраивается в executor, которому действительно принадлежит PlayerWorker.
/// Graphics/lease owner остаётся рядом в executor и реализует RetirementOwner.
pub struct CoreWorkerLifecycle {
    worker: PlayerWorker,
    release: Option<(InstalledMediaRelease, InstalledMediaReleaseReceipt)>,
    completed_release: Option<(InstalledMediaRelease, ReleasePoll)>,
}
impl CoreWorkerLifecycle {
    pub fn new(worker: PlayerWorker) -> Self {
        Self {
            worker,
            release: None,
            completed_release: None,
        }
    }
    pub fn poll_release(&mut self, intent: InstalledMediaRelease) -> ReleasePoll {
        if let Some((original, outcome)) = &self.completed_release {
            if *original != intent {
                return ReleasePoll::IdentityMismatch {
                    original: *original,
                    requested: intent,
                };
            }
            return outcome.clone();
        }
        if let Some((original, _)) = &self.release {
            if *original != intent {
                return ReleasePoll::IdentityMismatch {
                    original: *original,
                    requested: intent,
                };
            }
        } else {
            match self.worker.release_installed_media(intent) {
                Ok(receipt) => self.release = Some((intent, receipt)),
                Err(error) => return ReleasePoll::SendError(error),
            }
        }
        // Receipt сохранён выше; отсутствие трактуем как «ещё не готово», а не panic.
        let Some((_, receipt)) = &self.release else {
            return ReleasePoll::Pending;
        };
        let outcome = match receipt.try_take_outcome() {
            Ok(None) => return ReleasePoll::Pending,
            Ok(Some(outcome)) => ReleasePoll::Outcome(outcome),
            Err(error) => ReleasePoll::ReceiptError(error),
        };
        self.release = None;
        self.completed_release = Some((intent, outcome.clone()));
        outcome
    }
    pub fn poll_shutdown(&mut self) -> PlayerWorkerShutdownOutcome {
        // Deadline «сейчас» только запрашивает shutdown/проверяет is_finished;
        // UI owner не паркует поток и не блокирует до завершения worker.
        self.worker
            .shutdown_before(PlayerWorkerShutdownDeadline::at(Instant::now()))
    }
}
