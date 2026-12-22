//! Очистка голоса глазами приложения: где лежит чистый звук и кто его готовит.
use crate::model::ids::ClipId;
use media_engine::{
    Gpu, Neural,
    cleaning::{CleaningProgress, VoiceCleaner},
    error::EngineError,
    timeline::{VoiceNeed, VoiceShelf},
};
use std::path::PathBuf;

/// Папка программы в общем кеше и папка чистого звука внутри неё.
const APP_FOLDER: &str = "fasticut";
const VOICES_FOLDER: &str = "clean-voices";

/// Где лежит очищенный звук. Это кеш: его можно удалить, и он посчитается снова.
pub(crate) fn system_shelf() -> VoiceShelf {
    let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache"));
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|folder| !folder.is_empty())
        .map(PathBuf::from)
        .or_else(home)
        // Домашней папки нет: временная хуже только тем, что её чистит система.
        .unwrap_or_else(std::env::temp_dir);
    VoiceShelf::new(base.join(APP_FOLDER).join(VOICES_FOLDER))
}

/// Тот, кто чистит голоса открытого монтажа.
pub(crate) trait VoiceCleaning {
    fn shelf(&self) -> &VoiceShelf;
    /// Говорит, что нужно теперь; прежние просьбы забываются.
    fn want(&mut self, needs: Vec<VoiceNeed>);
    /// Как идёт очистка клипа. `None`: клип о ней не просил.
    fn progress(&self, clip: ClipId) -> Option<CleaningProgress>;
}

/// Настоящая очистка: нейросеть на видеокарте окна.
pub(crate) struct GpuVoiceCleaning {
    shelf: VoiceShelf,
    cleaner: VoiceCleaner,
}

impl GpuVoiceCleaning {
    /// `wake` будит окно, когда готов ещё кусок.
    pub(crate) fn new(
        gpu: Gpu,
        shelf_limit: u64,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, EngineError> {
        // О каждом коротком шаге сети окну знать незачем: будит его только готовый кусок.
        let started = Neural::start(gpu, || {})
            .and_then(|neural| VoiceCleaner::start(neural, shelf_limit, wake));
        Ok(Self {
            shelf: system_shelf(),
            cleaner: started.map_err(|error| EngineError::Neural(error.to_string()))?,
        })
    }
}

impl VoiceCleaning for GpuVoiceCleaning {
    fn shelf(&self) -> &VoiceShelf {
        &self.shelf
    }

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
    #[derive(Clone)]
    pub(crate) struct FakeVoiceCleaning {
        shelf: VoiceShelf,
        state: Arc<Mutex<FakeState>>,
    }

    impl Default for FakeVoiceCleaning {
        fn default() -> Self {
            Self {
                shelf: VoiceShelf::new("/nonexistent/clean-voices".into()),
                state: Arc::default(),
            }
        }
    }

    impl FakeVoiceCleaning {
        pub(crate) fn state(&self) -> MutexGuard<'_, FakeState> {
            self.state.lock().unwrap()
        }
    }

    impl VoiceCleaning for FakeVoiceCleaning {
        fn shelf(&self) -> &VoiceShelf {
            &self.shelf
        }

        fn want(&mut self, needs: Vec<VoiceNeed>) {
            self.state().wanted = needs;
        }

        fn progress(&self, clip: ClipId) -> Option<CleaningProgress> {
            self.state().progress.get(&clip).cloned()
        }
    }
}
