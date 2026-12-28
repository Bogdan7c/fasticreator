//! Очистка голоса глазами приложения: где лежит чистый звук и кто его готовит.
use crate::model::ids::ClipId;
use media_engine::{
    Neural,
    cleaning::{CleaningProgress, VoiceCleaner},
    error::EngineError,
    timeline::VoiceNeed,
};

/// Тот, кто чистит голоса открытого монтажа.
pub trait VoiceCleaning {
    /// Говорит, что нужно теперь; прежние просьбы забываются.
    fn want(&mut self, needs: Vec<VoiceNeed>);
    /// Как идёт очистка клипа. `None`: клип о ней не просил.
    fn progress(&self, clip: ClipId) -> Option<CleaningProgress>;
}

/// Настоящая очистка: нейросеть на видеокарте окна.
pub struct GpuVoiceCleaning {
    cleaner: VoiceCleaner,
}

impl GpuVoiceCleaning {
    /// `wake` будит окно, когда готов ещё кусок.
    pub fn new(
        neural: Neural,
        shelf_limit: u64,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, EngineError> {
        let cleaner = VoiceCleaner::start(neural, shelf_limit, wake)
            .map_err(|error| EngineError::Neural(error.to_string().into()))?;
        Ok(Self { cleaner })
    }
}

impl VoiceCleaning for GpuVoiceCleaning {
    fn want(&mut self, needs: Vec<VoiceNeed>) {
        self.cleaner.want(needs);
    }

    fn progress(&self, clip: ClipId) -> Option<CleaningProgress> {
        self.cleaner.progress(clip.value())
    }
}

/// Очистка для проверок окна: ничего не считает, а ход работы задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, MutexGuard},
    };

    #[derive(Default)]
    pub struct FakeState {
        pub wanted: Vec<VoiceNeed>,
        pub progress: HashMap<ClipId, CleaningProgress>,
    }

    /// Копия указывает на ту же очистку: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeVoiceCleaning(Arc<Mutex<FakeState>>);

    impl FakeVoiceCleaning {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            self.0.lock().unwrap()
        }
    }

    impl VoiceCleaning for FakeVoiceCleaning {
        fn want(&mut self, needs: Vec<VoiceNeed>) {
            self.state().wanted = needs;
        }

        fn progress(&self, clip: ClipId) -> Option<CleaningProgress> {
            self.state().progress.get(&clip).cloned()
        }
    }
}
