//! Звонок: будит того, кто ждёт новостей вне замка ядра.
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Звонить можно под любым замком: внутри только счётчик, чужого кода нет.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bell(Arc<Rings>);

#[derive(Debug, Default)]
struct Rings {
    count: Mutex<u64>,
    changed: Condvar,
}

impl Rings {
    fn count(&self) -> MutexGuard<'_, u64> {
        // Счётчик цел, даже если ждавший поток упал.
        self.count.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Bell {
    /// Звонок для того, кому его отдают: разбудят им, а о чём, решает тот, кто звонит.
    pub fn waker(&self) -> Waker {
        Waker(self.clone())
    }

    pub fn ring(&self) {
        let mut count = self.0.count();
        *count = count.wrapping_add(1);
        self.0.changed.notify_all();
    }

    pub fn ear(&self) -> Ear {
        Ear {
            heard: *self.0.count(),
            bell: self.clone(),
        }
    }
}

/// Слышит звонки с того мига, как его выдали: звонок между чтением и ожиданием не пропадает.
#[derive(Debug)]
pub struct Ear {
    bell: Bell,
    heard: u64,
}

/// Будит того, кто слушает этим ухом, даже когда новостей нет: пора заканчивать.
#[derive(Clone, Debug)]
pub struct Waker(Bell);

impl Waker {
    pub fn wake(&self) {
        self.0.ring();
    }
}

impl Ear {
    pub fn waker(&self) -> Waker {
        Waker(self.bell.clone())
    }

    /// Есть ли звонок, которого ещё не слушали. В отличие от [`has_news`](Self::has_news) не забирает его.
    pub fn has_unheard(&self) -> bool {
        *self.bell.0.count() != self.heard
    }

    /// Был ли звонок с прошлого раза. Не ждёт.
    pub fn has_news(&mut self) -> bool {
        let count = *self.bell.0.count();
        std::mem::replace(&mut self.heard, count) != count
    }

    /// Ждёт звонка не дольше `at_most` и говорит, был ли он. Зовут вне замка ядра.
    pub fn wait_for_news(&mut self, at_most: Duration) -> bool {
        let heard = self.heard;
        let rings = &self.bell.0;
        let (count, _) = rings
            .changed
            .wait_timeout_while(rings.count(), at_most, |count| *count == heard)
            .unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut self.heard, *count) != *count
    }
}
