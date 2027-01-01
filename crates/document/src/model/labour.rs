//! Счёт долгой работы над документом: обходов, сравнений, взвешиваний, исполненных пакетов, копий и освобождений.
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

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SEARCHES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Отмечает, что клип ищут по номеру: ради него проходят дорожку. Раз на кадр это ничего не стоит, а раз на каждый клип монтажа — уже квадрат.
#[inline]
pub(crate) fn note_search() {
    #[cfg(any(test, feature = "test-support"))]
    SEARCHES.with(|searches| searches.set(searches.get() + 1));
}

/// Сколько раз этот поток искал клипы по номеру.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn searches() -> u64 {
    SEARCHES.with(std::cell::Cell::get)
}

/// Лежит в каждой общей части документа и отмечает, что часть скопировали или освободили. Дорожка на тысячи клипов — это
/// тысячи указателей, и пройти их все — тоже долгая работа.
#[derive(Debug, Default)]
pub(crate) struct Witness;

impl Clone for Witness {
    #[inline]
    fn clone(&self) -> Self {
        note();
        Self
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for Witness {
    fn drop(&mut self) {
        note();
    }
}

/// Сколько раз этот поток обходил документы.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn done() -> u64 {
    DONE.with(std::cell::Cell::get)
}
