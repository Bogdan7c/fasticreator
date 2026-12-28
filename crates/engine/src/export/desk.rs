//! Одна очередь экспорта на всю программу.
use super::{ExportQueue, ExportRunner};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// В очередь ставят и окно, и клиенты ядра: видеоблок у видеокарты один, и два ролика разом он не запишет. Копия указывает
/// на ту же очередь.
#[derive(Clone)]
pub struct ExportDesk(Arc<Mutex<ExportQueue>>);

impl ExportDesk {
    /// `kept` — сколько законченных экспортов помнить: каждый держит снимок своего проекта.
    pub fn new(runner: Box<dyn ExportRunner>, kept: usize) -> Self {
        Self(Arc::new(Mutex::new(ExportQueue::new(runner, kept))))
    }

    /// Очередь под замком. Держат его мгновение: кодирует помощник, а здесь только список и снимки.
    pub fn queue(&self) -> MutexGuard<'_, ExportQueue> {
        // Упавший хозяин очереди её не портит: правки в ней неделимы.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
