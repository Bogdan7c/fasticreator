//! Распознавание и модели для проверок окна: ничего не считают и не скачивают, ход работы
//! задаёт тест. Копия указывает на то же самое: одна у приложения, другая у теста.
use super::*;
use model_store::{Model, Presence, StoreError};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, Weak},
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wanted {
    pub(crate) listener: Listener,
    pub(crate) needs: Vec<SpeechNeed>,
    pub(crate) reach: Reach,
}

#[derive(Default)]
pub(crate) struct SpeechState {
    /// Все заказы по порядку.
    pub(crate) wanted: Vec<Wanted>,
    pub(crate) transcripts: Transcripts,
    pub(crate) progress: Option<SpeechProgress>,
}

#[derive(Clone, Default)]
pub(crate) struct FakeSpeech(Arc<Mutex<SpeechState>>);

impl FakeSpeech {
    pub(crate) fn state(&self) -> MutexGuard<'_, SpeechState> {
        self.0.lock().unwrap()
    }
}

impl SpeechListening for FakeSpeech {
    fn shelf(&self) -> PathBuf {
        "/nonexistent/transcripts".into()
    }

    fn want(&mut self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach) {
        let mut state = self.state();
        state.wanted.push(Wanted {
            listener,
            needs,
            reach,
        });
        // Новый заказ стирает прежнюю неудачу, как и у настоящего.
        if matches!(state.progress, Some(SpeechProgress::Failed(_))) {
            state.progress = None;
        }
    }

    fn stop(&mut self) {
        self.state().progress = None;
    }

    fn transcripts(&self) -> Transcripts {
        self.state().transcripts.clone()
    }

    fn progress(&self) -> Option<SpeechProgress> {
        self.state().progress.clone()
    }
}

#[derive(Default)]
pub(crate) struct DownloadState {
    pub(crate) progress: (u64, u64),
    pub(crate) outcome: Option<Result<(), StoreError>>,
}

#[derive(Clone)]
pub(crate) struct FakeModels {
    models: Vec<Model>,
    words: Model,
    presence: Arc<Mutex<HashMap<String, Presence>>>,
    /// Последнее скачивание. Приложение бросило его — ссылка пуста.
    download: Arc<Mutex<Weak<Mutex<DownloadState>>>>,
}

impl Default for FakeModels {
    fn default() -> Self {
        let catalogue = model_store::Catalogue::built_in().unwrap();
        Self {
            models: catalogue.speech,
            words: catalogue.words,
            presence: Arc::default(),
            download: Arc::default(),
        }
    }
}

impl FakeModels {
    pub(crate) fn put(&self, model: &str, presence: Presence) {
        let mut known = self.presence.lock().unwrap();
        known.insert(model.to_owned(), presence);
    }

    /// Идущее скачивание.
    pub(crate) fn download(&self) -> Option<Arc<Mutex<DownloadState>>> {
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

impl SpeechModels for FakeModels {
    fn all(&self) -> &[Model] {
        &self.models
    }

    fn words(&self) -> &Model {
        &self.words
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
