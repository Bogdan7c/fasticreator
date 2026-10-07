//! Здесь teardown playback отделён от уничтожения GPU/window и от SaveFlow.
use super::PlaybackBridge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum ShutdownProgress {
    Draining,
    Complete,
}

impl PlaybackBridge {
    /// Вызывать только после close approval. Повторный poll не создаёт сессий,
    /// не повторяет release и не считает timeout/пустую очередь доказательством drain.
    pub(in crate::app) fn poll_confirmed_shutdown(&mut self) -> ShutdownProgress {
        self.deferred.clear();
        self.invalidation = super::invalidation::PlanInvalidation::default();
        self.retire();
        self.cleanup();
        // Ошибка не разрешает ранний close. Owner продолжает drain/retry;
        // причина видна в stderr даже когда обычные панели уже не принимают ввод.
        for error in self.errors.drain(..) {
            eprintln!("{error}");
        }
        if self.retiring.is_empty() && self.orphans.is_empty() {
            ShutdownProgress::Complete
        } else {
            ShutdownProgress::Draining
        }
    }
}
