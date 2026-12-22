//! Калитка отправки работы на видеокарту.
//!
//! Окно меняет размер только при пустой очереди: wgpu дожидается её сам, но если другой поток
//! успел отправить ещё кадр, настройка окна заканчивается ошибкой, а с ней и вся программа.
//! Поэтому потоки движка отправляют работу через калитку, а окно на время настройки её держит.

use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[derive(Clone, Debug, Default)]
pub(super) struct SubmissionGate(Arc<RwLock<()>>);

/// Пока жив, движок ничего нового на видеокарту не отправляет.
#[must_use = "без хранения калитка сразу откроется"]
pub struct QuietGpu<'a> {
    _closed: RwLockWriteGuard<'a, ()>,
}

impl SubmissionGate {
    /// Проход для одной отправки. Отправки разных потоков друг друга не ждут.
    pub(super) fn pass(&self) -> RwLockReadGuard<'_, ()> {
        // Под замком нет данных: паника чужого потока ничего не испортила.
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn close(&self) -> QuietGpu<'_> {
        QuietGpu {
            _closed: self.0.write().unwrap_or_else(PoisonError::into_inner),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn a_closed_gate_holds_other_threads_until_it_opens() {
        let gate = SubmissionGate::default();
        let quiet = gate.close();
        let (sent, passed) = channel();
        let other = gate.clone();
        let thread = std::thread::spawn(move || {
            let _pass = other.pass();
            sent.send(()).unwrap();
        });
        assert!(passed.recv_timeout(Duration::from_millis(50)).is_err());
        drop(quiet);
        assert!(passed.recv_timeout(Duration::from_secs(5)).is_ok());
        thread.join().unwrap();
    }

    #[test]
    fn a_panic_in_another_thread_does_not_jam_the_gate() {
        let gate = SubmissionGate::default();
        let other = gate.clone();
        let panicked = std::thread::spawn(move || {
            let _quiet = other.close();
            panic!("проверка");
        });
        assert!(panicked.join().is_err());
        drop(gate.pass());
        drop(gate.close());
    }
}
