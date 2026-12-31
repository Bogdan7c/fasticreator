//! Замок захвата. Проверки считают, сколько раз его брали: так видно, что кадр окна без съёмки не берёт ни одного.
#[cfg(any(test, feature = "test-support"))]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub(super) struct Guarded<T> {
    inner: Mutex<T>,
    #[cfg(any(test, feature = "test-support"))]
    taken: AtomicUsize,
}

impl<T> Guarded<T> {
    pub fn new(inner: T) -> Self {
        Self {
            inner: Mutex::new(inner),
            #[cfg(any(test, feature = "test-support"))]
            taken: AtomicUsize::new(0),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, T> {
        #[cfg(any(test, feature = "test-support"))]
        self.taken.fetch_add(1, Ordering::Relaxed);
        // Под этими замками только решают: упавший поток оставил после себя целое.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Сколько раз его взяли.
    #[cfg(any(test, feature = "test-support"))]
    pub fn taken(&self) -> usize {
        self.taken.load(Ordering::Relaxed)
    }
}
