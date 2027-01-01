//! Граница записи с микрофона: приложение проверяется без звуковой карты.
mod folder;

pub use folder::{folder_for, is_take};

use media_engine::{
    error::EngineError,
    playback::Wake,
    recording::{Recorder, RecordingPhase},
};
use std::path::{Path, PathBuf};

/// Идущая запись. Уходя, дописывает файл и оставляет его на диске.
pub trait VoiceRun {
    fn phase(&self) -> RecordingPhase;
    /// Столбики волны, начиная с номера `known`.
    fn peaks_after(&self, known: usize) -> Vec<f32>;
    /// Просит закончить; готовый дубль появится в `phase`.
    fn finish(&self);
    /// Бросает запись, не дожидаясь микрофона. Файл исчезнет сам.
    fn abandon(self: Box<Self>);
    /// Больше не ждёт запись: она допишет файл сама, и он останется на диске.
    fn leave(self: Box<Self>);
}

pub trait VoiceInput {
    /// Начинает писать в новый файл этой папки: заводит её и выбирает имя поток записи. Отказ диска или микрофона приходит через [`VoiceRun::phase`].
    fn start(&mut self, folder: PathBuf) -> Box<dyn VoiceRun>;
}

/// Свободное место в папке записей. Ходит на диск.
fn new_place_in(folder: &Path) -> Result<PathBuf, EngineError> {
    folder::new_take_in(folder).map_err(|error| EngineError::Output {
        path: folder.to_owned(),
        reason: error.to_string(),
    })
}

/// Микрофон, выбранный в системе.
pub struct SystemMicrophone(Wake);

impl SystemMicrophone {
    pub fn new(wake: Wake) -> Self {
        Self(wake)
    }
}

impl VoiceInput for SystemMicrophone {
    fn start(&mut self, folder: PathBuf) -> Box<dyn VoiceRun> {
        let place = move || new_place_in(&folder);
        Box::new(Recorder::start(place, self.0.clone()))
    }
}

impl VoiceRun for Recorder {
    fn phase(&self) -> RecordingPhase {
        Recorder::phase(self)
    }

    fn peaks_after(&self, known: usize) -> Vec<f32> {
        Recorder::peaks_after(self, known)
    }

    fn finish(&self) {
        Recorder::finish(self);
    }

    fn abandon(self: Box<Self>) {
        Recorder::abandon(*self);
    }

    fn leave(self: Box<Self>) {
        Recorder::leave(*self);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    //! Микрофон, которым управляет тест.
    use super::*;
    use std::sync::{Arc, Mutex, MutexGuard};

    pub struct FakeMicrophoneState {
        pub phase: RecordingPhase,
        pub peaks: Vec<f32>,
        /// Чем ответить на просьбу закончить.
        pub on_finish: Option<RecordingPhase>,
        /// Файлы всех начатых записей.
        pub started: Vec<PathBuf>,
    }

    /// Копия указывает на тот же микрофон: одна у приложения, другая у теста.
    #[derive(Clone)]
    pub struct FakeMicrophone(Arc<Mutex<FakeMicrophoneState>>);

    impl Default for FakeMicrophone {
        fn default() -> Self {
            Self(Arc::new(Mutex::new(FakeMicrophoneState {
                phase: RecordingPhase::Opening,
                peaks: Vec::new(),
                on_finish: None,
                started: Vec::new(),
            })))
        }
    }

    impl FakeMicrophone {
        pub fn state(&self) -> MutexGuard<'_, FakeMicrophoneState> {
            self.0.lock().unwrap()
        }
    }

    impl VoiceInput for FakeMicrophone {
        fn start(&mut self, folder: PathBuf) -> Box<dyn VoiceRun> {
            let mut state = self.state();
            state.peaks.clear();
            state.phase = match new_place_in(&folder) {
                Ok(path) => {
                    // Настоящая запись сразу занимает имя на диске.
                    std::fs::write(&path, b"").unwrap();
                    state.started.push(path);
                    RecordingPhase::Opening
                }
                Err(error) => RecordingPhase::Failed(error),
            };
            Box::new(self.clone())
        }
    }

    impl VoiceRun for FakeMicrophone {
        fn phase(&self) -> RecordingPhase {
            self.state().phase.clone()
        }

        fn peaks_after(&self, known: usize) -> Vec<f32> {
            let state = self.state();
            state.peaks.get(known..).unwrap_or_default().to_vec()
        }

        fn finish(&self) {
            let mut state = self.state();
            if let Some(answer) = state.on_finish.take() {
                state.phase = answer;
            }
        }

        fn abandon(self: Box<Self>) {
            let state = self.state();
            std::fs::remove_file(state.started.last().unwrap()).unwrap();
        }

        fn leave(self: Box<Self>) {}
    }
}
