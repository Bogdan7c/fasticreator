//! Очередь к видеоблоку видеокарты.
//!
//! На AMD (Radeon 780M, Mesa 26.3, ядро 7.3) кодирование одновременно с работой декодера
//! из другого потока подвешивает видеоблок, и драйвер его сбрасывает. Поэтому экспорт берёт
//! блок целиком, а превью и миниатюры ждут его конца. Декодеры друг другу не мешают.
use std::{
    cell::Cell,
    marker::PhantomData,
    sync::{
        RwLock, RwLockReadGuard, RwLockWriteGuard,
        atomic::{AtomicBool, Ordering},
    },
};

static BLOCK: RwLock<()> = RwLock::new(());
static EXCLUSIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Поток экспорта сам декодирует исходники и не должен ждать самого себя.
    static OWNED_BY_THIS_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Право декодировать, пока значение живо.
pub(crate) struct DecodePermit {
    /// Пусто у владельца блока: право у него уже есть.
    _guard: Option<RwLockReadGuard<'static, ()>>,
}

/// Видеоблок целиком. Остаётся в потоке, который его взял.
pub(crate) struct ExclusiveUse {
    _guard: RwLockWriteGuard<'static, ()>,
    _not_send: PhantomData<*const ()>,
}

/// Ждёт, если идёт экспорт в другом потоке.
pub(crate) fn decode_permit() -> DecodePermit {
    // Под замком нет данных, которые могла бы испортить паника другого потока.
    let guard = (!OWNED_BY_THIS_THREAD.get()).then(|| {
        BLOCK
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    });
    DecodePermit { _guard: guard }
}

/// Ждёт завершения чужих вызовов декодера и чужого экспорта. Повторно в том же потоке
/// не вызывается: экспорт не вкладывается в экспорт.
pub(crate) fn take_exclusive() -> ExclusiveUse {
    let guard = BLOCK
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    OWNED_BY_THIS_THREAD.set(true);
    EXCLUSIVE.store(true, Ordering::Release);
    ExclusiveUse {
        _guard: guard,
        _not_send: PhantomData,
    }
}

/// Занят ли видеоблок экспортом. Превью по этому признаку замирает, а не зависает.
pub(crate) fn is_exclusive() -> bool {
    EXCLUSIVE.load(Ordering::Acquire)
}

impl Drop for ExclusiveUse {
    fn drop(&mut self) {
        EXCLUSIVE.store(false, Ordering::Release);
        OWNED_BY_THIS_THREAD.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn owner_decodes_freely_while_other_threads_wait() {
        let exclusive = take_exclusive();
        drop(decode_permit());
        assert!(is_exclusive());
        let (sender, receiver) = mpsc::channel();
        let waiting = std::thread::spawn(move || {
            let _permit = decode_permit();
            sender.send(()).unwrap();
        });
        assert!(receiver.recv_timeout(Duration::from_millis(100)).is_err());
        drop(exclusive);
        receiver.recv_timeout(Duration::from_secs(30)).unwrap();
        waiting.join().unwrap();
    }
}
