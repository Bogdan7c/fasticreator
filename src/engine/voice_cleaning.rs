//! Очистка голоса глазами приложения: где лежит чистый звук и кто его готовит.
use crate::model::ids::ClipId;
use media_engine::{
    Neural,
    cleaning::{CleaningProgress, VoiceCleaner},
    error::EngineError,
    timeline::VoiceNeed,
};

/// Тот, кто чистит голоса открытого монтажа.
pub(crate) trait VoiceCleaning {
    /// Говорит, что нужно теперь; прежние просьбы забываются.
    fn want(&mut self, needs: Vec<VoiceNeed>);
    /// Как идёт очистка клипа. `None`: клип о ней не просил.
    fn progress(&self, clip: ClipId) -> Option<CleaningProgress>;
}

/// Настоящая очистка: нейросеть на видеокарте окна.
pub(crate) struct GpuVoiceCleaning {
    cleaner: VoiceCleaner,
}

impl GpuVoiceCleaning {
    /// `wake` будит окно, когда готов ещё кусок.
    pub(crate) fn new(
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
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, MutexGuard},
    };

    #[derive(Default)]
    pub(crate) struct FakeState {
        pub(crate) wanted: Vec<VoiceNeed>,
        pub(crate) progress: HashMap<ClipId, CleaningProgress>,
    }

    /// Копия указывает на ту же очистку: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub(crate) struct FakeVoiceCleaning(Arc<Mutex<FakeState>>);

    impl FakeVoiceCleaning {
        pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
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
