//! Поручение: то, что заказавшая программа передаёт исполнителю мимо ядра.
use std::{
    any::Any,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Всё нужное для работы одним значением: снимок проекта и настройки экспорта. Ядро его только носит: с работой, которую
/// отменили до начала, пропадает и поручение, и искать его по спискам никому не надо.
#[derive(Clone)]
pub struct Errand {
    thing: Arc<dyn Any + Send + Sync>,
    taken: Option<Taken>,
}

/// Взяло ли ядро работу. Поручение пропадает и тогда, когда заказ не приняли, и тогда, когда принятую работу отменили до начала, а это не одно и то же: от первого не остаётся
/// ничего, вторую человек видел и захочет повторить. Копия — о том же.
#[derive(Clone, Debug, Default)]
pub struct Taken(Arc<AtomicBool>);

impl Taken {
    pub fn is_so(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl Errand {
    pub fn new(errand: impl Any + Send + Sync) -> Self {
        Self {
            thing: Arc::new(errand),
            taken: None,
        }
    }

    /// То же, и по `taken` видно, взяли ли работу.
    pub fn telling(errand: impl Any + Send + Sync, taken: Taken) -> Self {
        Self {
            taken: Some(taken),
            ..Self::new(errand)
        }
    }

    /// Работу взяли. Зовут под замком ядра: здесь только отметка.
    pub(super) fn is_taken(&self) {
        if let Some(Taken(taken)) = &self.taken {
            taken.store(true, Ordering::Release);
        }
    }

    /// `None` — поручение другого вида.
    pub fn open<Own: Any + Send + Sync>(self) -> Option<Arc<Own>> {
        self.thing.downcast().ok()
    }
}

/// Одно и то же ли это поручение. Содержимого ядро не знает и сравнить не может.
impl PartialEq for Errand {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.thing, &other.thing)
    }
}

impl fmt::Debug for Errand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Errand")
    }
}
