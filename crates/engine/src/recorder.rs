//! Граница записи с микрофона: приложение проверяется без звуковой карты.
use media_engine::{
    playback::Wake,
    recording::{Recorder, RecordingPhase},
};
use std::path::PathBuf;

/// Идущая запись. Уходя, дописывает файл и оставляет его на диске.
pub trait VoiceRun {
    fn phase(&self) -> RecordingPhase;
    /// Столбики волны, начиная с номера `known`.
    fn peaks_after(&self, known: usize) -> Vec<f32>;
    /// Просит закончить; готовый дубль появится в `phase`.
    fn finish(&self);
    /// Бросает запись, не дожидаясь микрофона. Файл исчезнет сам.
    fn abandon(self: Box<Self>);
}

pub trait VoiceInput {
    /// Начинает писать в новый файл. Отказ микрофона приходит через [`VoiceRun::phase`].
    fn start(&mut self, path: PathBuf) -> Box<dyn VoiceRun>;
}

/// Микрофон, выбранный в системе.
pub struct SystemMicrophone(Wake);

impl SystemMicrophone {
    pub fn new(wake: Wake) -> Self {
        Self(wake)
    }
}

impl VoiceInput for SystemMicrophone {
    fn start(&mut self, path: PathBuf) -> Box<dyn VoiceRun> {
        Box::new(Recorder::start(path, self.0.clone()))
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
        fn start(&mut self, path: PathBuf) -> Box<dyn VoiceRun> {
            let mut state = self.state();
            // Настоящая запись сразу занимает имя на диске.
            std::fs::write(&path, b"").unwrap();
            state.started.push(path);
            state.phase = RecordingPhase::Opening;
            state.peaks.clear();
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
    }
}
