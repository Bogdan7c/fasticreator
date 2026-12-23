//! Распознавание для проверок окна: ничего не считает, ход работы задаёт тест. Копия указывает на то же самое: одна у приложения, другая у теста.
use super::*;
use std::sync::{Arc, Mutex, MutexGuard};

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
