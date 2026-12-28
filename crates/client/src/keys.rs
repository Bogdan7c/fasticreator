//! Ключи повтора: их придумывает библиотека. У ядра они свои на каждого клиента, поэтому хватает счёта, а начало отличает
//! один запуск программы от другого, когда та вернулась на прежнее место.
use protocol::{GestureId, OperationId, OutOfRange};
use std::{
    hash::{BuildHasher, RandomState},
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) struct Keys {
    start: u64,
    given: AtomicU64,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            // Случайность стандартной библиотеки: отдельной ради этого не заводят, секретов здесь нет.
            start: RandomState::new().hash_one(std::process::id()),
            given: AtomicU64::new(0),
        }
    }
}

impl Keys {
    fn count(&self) -> u64 {
        self.given.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn operation(&self) -> Result<OperationId, OutOfRange> {
        OperationId::new(format!("{:016x}-{}", self.start, self.count()))
    }

    pub fn gesture(&self) -> GestureId {
        GestureId(self.count())
    }
}
