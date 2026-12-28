//! Поручение: то, что заказавшая программа передаёт исполнителю мимо ядра.
use std::{any::Any, fmt, sync::Arc};

/// Всё нужное для работы одним значением: снимок проекта и настройки экспорта. Ядро его только носит: с работой, которую
/// отменили до начала, пропадает и поручение, и искать его по спискам никому не надо.
#[derive(Clone)]
pub struct Errand(Arc<dyn Any + Send + Sync>);

impl Errand {
    pub fn new(errand: impl Any + Send + Sync) -> Self {
        Self(Arc::new(errand))
    }

    /// `None` — поручение другого вида.
    pub fn open<Own: Any + Send + Sync>(self) -> Option<Arc<Own>> {
        self.0.downcast().ok()
    }
}

/// Одно и то же ли это поручение. Содержимого ядро не знает и сравнить не может.
impl PartialEq for Errand {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Errand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Errand")
    }
}
