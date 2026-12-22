//! Модели распознавания глазами приложения: какие бывают, какие уже скачаны.
use model_store::{Catalogue, Download, Model, Presence, Store, StoreError};
use std::{path::PathBuf, sync::Arc};

const MODELS_FOLDER: &str = "models";

pub(crate) trait SpeechModels {
    /// Все модели; первая — та, что предлагается сразу. Список никогда не пуст.
    fn all(&self) -> &[Model];
    /// Модель, которая находит слова в звуке: нужна вместе с любой из [`Self::all`].
    fn words(&self) -> &Model;
    fn presence(&self, model: &Model) -> Presence;
    /// Папка с файлами модели.
    fn folder(&self, model: &Model) -> PathBuf;
    /// Начинает или продолжает скачивание. Брошенный ответ его останавливает, а скачанное
    /// остаётся на диске.
    fn download(&mut self, model: &Model) -> Result<Box<dyn ModelDownload>, StoreError>;
}

pub(crate) trait ModelDownload {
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

/// Модели в папке программы.
pub(crate) struct StoredModels {
    models: Vec<Model>,
    words: Model,
    store: Store,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl StoredModels {
    /// `data_folder` — папка программы. `wake` будит окно, когда скачивание продвинулось.
    pub(crate) fn new(
        data_folder: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        let Catalogue {
            speech: models,
            words,
        } = Catalogue::built_in()?;
        anyhow::ensure!(!models.is_empty(), "в каталоге нет моделей речи");
        Ok(Self {
            models,
            words,
            store: Store::new(data_folder.join(MODELS_FOLDER)),
            wake: Arc::new(wake),
        })
    }
}

impl SpeechModels for StoredModels {
    fn all(&self) -> &[Model] {
        &self.models
    }

    fn words(&self) -> &Model {
        &self.words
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
