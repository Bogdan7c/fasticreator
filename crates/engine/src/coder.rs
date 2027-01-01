//! Кодер видеокарты под расписку: он один, а нужен и видео, и плёнкам кеша.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Второго кодера рядом видеокарта не терпит, поэтому тот, кто пишет плёнки кеша, держит расписку, пока его процесс не вышел, а видео тем временем не начинают. Даёт её
/// [`ExportDesk`](crate::export::ExportDesk): что ждёт записи, знает очередь.
pub struct Coder {
    is_lent: Arc<AtomicBool>,
}

impl Coder {
    /// `None` — расписка ещё у прежнего.
    pub(crate) fn lent_by(is_lent: &Arc<AtomicBool>) -> Option<Self> {
        let is_free = !is_lent.swap(true, Ordering::AcqRel);
        is_free.then(|| Self {
            is_lent: Arc::clone(is_lent),
        })
    }
}

impl Drop for Coder {
    fn drop(&mut self) {
        self.is_lent.store(false, Ordering::Release);
    }
}
