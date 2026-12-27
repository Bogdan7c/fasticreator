//! Счёт долгой работы над документом: обходов, сравнений, взвешиваний, исполненных пакетов.
//!
//! Он нужен проверкам. Под замком сессии такой работы быть не должно, а по времени это не поймать: оно зависит от машины. В
//! обычной сборке здесь пусто.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static DONE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Отмечает, что этот поток начал обходить документ.
#[inline]
pub(crate) fn note() {
    #[cfg(any(test, feature = "test-support"))]
    DONE.with(|done| done.set(done.get() + 1));
}

/// Сколько раз этот поток обходил документы.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn done() -> u64 {
    DONE.with(std::cell::Cell::get)
}
