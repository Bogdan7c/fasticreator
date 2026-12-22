//! Менеджер моделей. Веса загружаются при первом обращении, дальше ими пользуются все
//! задания. Когда память нужнее другим или модель давно не нужна, она уходит.
use crate::error::Result;
use gpu::{Evictable, Gpu};
use std::{
    any::Any,
    sync::{Arc, Mutex, PoisonError, TryLockError},
    time::{Duration, Instant},
};

/// Модель: веса в видеопамяти и собранные шейдеры.
pub trait Model: Any + Send + Sync + Sized {
    /// Чем модели одного вида отличаются друг от друга: например, папкой с весами. Пустой, если
    /// модель такая одна.
    type Key: Any + Clone + Eq + Send;

    /// Загружает модель. Зовётся на потоке нейросетей.
    fn load(gpu: &Gpu, key: &Self::Key) -> Result<Self>;

    /// Сколько видеопамяти освободится, если модель убрать.
    fn bytes(&self) -> u64;

    /// Держит ли веса кто-то кроме самой модели: незаконченная запись или прогон. Тогда,
    /// убрав модель, памяти не освободить.
    fn is_held(&self) -> bool {
        false
    }
}

type AnyModel = dyn Any + Send + Sync;

struct Loaded {
    key: Box<dyn Any + Send>,
    model: Arc<AnyModel>,
    is_held: fn(&AnyModel) -> bool,
    bytes: u64,
    last_used: Instant,
}

impl Loaded {
    /// Моделью никто не пользуется: единственная ссылка наша, и веса больше никто не держит.
    fn is_idle(&self) -> bool {
        Arc::strong_count(&self.model) == 1 && !(self.is_held)(&*self.model)
    }
}

#[derive(Default)]
pub(crate) struct Shelf(Mutex<Vec<Loaded>>);

impl Shelf {
    /// Отдаёт модель, загружая её при первом обращении.
    pub(crate) fn take<M: Model>(&self, gpu: &Gpu, key: &M::Key) -> Result<Arc<M>> {
        if let Some(model) = self.find::<M>(key) {
            return Ok(model);
        }
        // Загружаем без замка: выделение памяти может попросить эту же полку подвинуться.
        let model = Arc::new(M::load(gpu, key)?);
        let loaded = Loaded {
            key: Box::new(key.clone()),
            bytes: model.bytes(),
            model: model.clone(),
            is_held: |model| model.downcast_ref::<M>().is_some_and(M::is_held),
            last_used: Instant::now(),
        };
        self.lock().push(loaded);
        Ok(model)
    }

    fn find<M: Model>(&self, key: &M::Key) -> Option<Arc<M>> {
        let mut models = self.lock();
        let loaded = models.iter_mut().find(|loaded| {
            // У двух видов моделей ключ может быть одного типа, поэтому сверяются оба.
            loaded.model.is::<M>() && loaded.key.downcast_ref() == Some(key)
        })?;
        loaded.last_used = Instant::now();
        loaded.model.clone().downcast::<M>().ok()
    }

    /// Убирает модели, к которым давно не обращались.
    pub(crate) fn release_older_than(&self, age: Duration) {
        self.lock()
            .retain(|loaded| !loaded.is_idle() || loaded.last_used.elapsed() < age);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Loaded>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Evictable for Shelf {
    fn release_unused(&self, wanted: u64) -> u64 {
        let mut models = match self.0.try_lock() {
            Ok(models) => models,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            // Полкой сейчас пользуются: ждать здесь нельзя.
            Err(TryLockError::WouldBlock) => return 0,
        };
        // Сначала то, что лежит без дела дольше.
        models.sort_by_key(|loaded| loaded.last_used);
        let mut released = 0;
        models.retain(|loaded| {
            if released >= wanted || !loaded.is_idle() {
                return true;
            }
            released += loaded.bytes;
            false
        });
        released
    }
}
