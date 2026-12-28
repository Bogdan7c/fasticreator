//! Модели нейросетей глазами приложения: какие бывают, какие уже скачаны.
use model_store::{Catalogue, Download, Model, Presence, Store, StoreError};
use std::{path::PathBuf, sync::Arc};

const MODELS_FOLDER: &str = "models";

pub trait ModelLibrary {
    /// Все модели по назначению. Моделей речи, слежения, поверхностей и края не меньше одной,
    /// первая предлагается сразу.
    fn catalogue(&self) -> &Catalogue;
    fn presence(&self, model: &Model) -> Presence;
    /// Папка с файлами модели.
    fn folder(&self, model: &Model) -> PathBuf;
    /// Начинает или продолжает скачивание. Брошенный ответ его останавливает, а скачанное
    /// остаётся на диске.
    fn download(&mut self, model: &Model) -> Result<Box<dyn ModelDownload>, StoreError>;

    /// Сколько байт модели ещё не скачано.
    fn missing(&self, model: &Model) -> u64 {
        match self.presence(model) {
            Presence::Ready => 0,
            // Все байты на месте, но сумма ещё не сверена: модель пока не готова.
            Presence::Partial { bytes } => model.bytes().saturating_sub(bytes).max(1),
            Presence::Absent => model.bytes(),
        }
    }
}

pub trait ModelDownload {
    /// Сколько байт уже есть и сколько всего.
    fn progress(&self) -> (u64, u64);
    /// Чем кончилось; ответ отдаётся один раз.
    fn poll(&self) -> Option<Result<(), StoreError>>;
}

impl ModelDownload for Download {
    fn progress(&self) -> (u64, u64) {
        self.progress()
    }

    fn poll(&self) -> Option<Result<(), StoreError>> {
        Some(self.poll()?.map(|_| ()))
    }
}

/// Модели в папке программы. Копия смотрит в ту же папку.
#[derive(Clone)]
pub struct StoredModels {
    catalogue: Arc<Catalogue>,
    store: Arc<Store>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl StoredModels {
    /// `data_folder` — папка программы. `wake` будит окно, когда скачивание продвинулось.
    pub fn new(
        data_folder: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let catalogue = Catalogue::built_in()?;
        anyhow::ensure!(!catalogue.speech.is_empty(), "в каталоге нет моделей речи");
        anyhow::ensure!(
            !catalogue.tracking.is_empty(),
            "в каталоге нет моделей слежения"
        );
        anyhow::ensure!(
            !catalogue.surfaces.is_empty(),
            "в каталоге нет моделей поверхностей"
        );
        anyhow::ensure!(
            !catalogue.matting.is_empty(),
            "в каталоге нет моделей мягкого края"
        );
        Ok(Self {
            catalogue: Arc::new(catalogue),
            store: Arc::new(Store::new(data_folder.join(MODELS_FOLDER))),
            wake: Arc::new(wake),
        })
    }
}

impl ModelLibrary for StoredModels {
    fn catalogue(&self) -> &Catalogue {
        &self.catalogue
    }

    fn presence(&self, model: &Model) -> Presence {
        self.store.presence(model)
    }

    fn folder(&self, model: &Model) -> PathBuf {
        self.store.folder(model)
    }

    fn download(&mut self, model: &Model) -> Result<Box<dyn ModelDownload>, StoreError> {
        let wake = self.wake.clone();
        let download = self.store.download(model, move || wake())?;
        Ok(Box::new(download))
    }
}

/// Модели для проверок окна: ничего не скачивают, ход работы задаёт тест. Копия указывает на то
/// же самое: одна у приложения, другая у теста.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Mutex, Weak},
    };

    #[derive(Default)]
    pub struct DownloadState {
        pub progress: (u64, u64),
        pub outcome: Option<Result<(), StoreError>>,
    }

    #[derive(Clone)]
    pub struct FakeModels {
        catalogue: Catalogue,
        presence: Arc<Mutex<HashMap<String, Presence>>>,
        /// Последнее скачивание. Приложение бросило его — ссылка пуста.
        download: Arc<Mutex<Weak<Mutex<DownloadState>>>>,
    }

    impl Default for FakeModels {
        fn default() -> Self {
            Self {
                catalogue: Catalogue::built_in().unwrap(),
                presence: Arc::default(),
                download: Arc::default(),
            }
        }
    }

    impl FakeModels {
        pub fn put(&self, model: &str, presence: Presence) {
            let mut known = self.presence.lock().unwrap();
            known.insert(model.to_owned(), presence);
        }

        /// Идущее скачивание.
        pub fn download(&self) -> Option<Arc<Mutex<DownloadState>>> {
            self.download.lock().unwrap().upgrade()
        }
    }

    struct FakeDownload(Arc<Mutex<DownloadState>>);

    impl ModelDownload for FakeDownload {
        fn progress(&self) -> (u64, u64) {
            self.0.lock().unwrap().progress
        }

        fn poll(&self) -> Option<Result<(), StoreError>> {
            self.0.lock().unwrap().outcome.take()
        }
    }

    impl ModelLibrary for FakeModels {
        fn catalogue(&self) -> &Catalogue {
            &self.catalogue
        }

        fn presence(&self, model: &Model) -> Presence {
            let known = self.presence.lock().unwrap();
            known.get(&model.id).copied().unwrap_or(Presence::Absent)
        }

        fn folder(&self, model: &Model) -> PathBuf {
            PathBuf::from("/nonexistent/models").join(&model.id)
        }

        fn download(&mut self, model: &Model) -> Result<Box<dyn ModelDownload>, StoreError> {
            let state = Arc::new(Mutex::new(DownloadState {
                progress: (0, model.bytes()),
                outcome: None,
            }));
            *self.download.lock().unwrap() = Arc::downgrade(&state);
            Ok(Box::new(FakeDownload(state)))
        }
    }
}
