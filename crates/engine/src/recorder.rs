//! Граница записи с микрофона: приложение проверяется без звуковой карты.
mod folder;

pub use folder::{folders_for, is_take};

use media_engine::{
    playback::Wake,
    recording::{Cutoff, LostSound, Recorder, RecordingPhase, RecordingRules, TakeFolders},
};
use std::{path::PathBuf, sync::Arc};

/// Идущая запись. Отпустили её — микрофон закроется, а файл допишется и останется на диске.
pub trait VoiceRun {
    fn phase(&self) -> RecordingPhase;
    /// Открыт ли микрофон на самом деле, а не по чьей-то просьбе. Другого повода показывать, что слушают, нет.
    fn is_microphone_open(&self) -> bool;
    /// Тот же признак для чужого потока: спрашивать можно и без записи, и без кадра окна.
    fn light(&self) -> Arc<dyn Fn() -> bool + Send + Sync>;
    /// Сколько сказанного уже пропало.
    fn lost(&self) -> LostSound;
    /// Файлы со сказанным, из которых дубля не вышло: они целы и ждут под рабочими именами. Известно, когда запись кончилась.
    fn left(&self) -> Vec<PathBuf>;
    /// Столбики волны, начиная с номера `known`.
    fn peaks_after(&self, known: usize) -> Vec<f32>;
    /// Просит закончить; готовый дубль появится в `phase`.
    fn finish(&self);
    /// Человек отменил запись: она уходит вместе с файлом, и ждать этого никого не просят. Микрофон при этом ещё может быть открыт: пока он не закрылся, запись держат.
    fn abandon(&self);
}

/// Куда и как писать.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceOrder {
    pub folders: TakeFolders,
    pub rules: RecordingRules,
}

pub trait VoiceInput {
    /// Начинает писать в новый файл: папку заводит и имя выбирает поток записи. Отказ диска или микрофона приходит через [`VoiceRun::phase`].
    /// `cutoff` поток микрофона спрашивает сам: по нему запись обрывают, не дожидаясь хозяина.
    fn start(&mut self, order: VoiceOrder, cutoff: Cutoff) -> Box<dyn VoiceRun>;
}

/// Микрофон, выбранный в системе.
pub struct SystemMicrophone(Wake);

impl SystemMicrophone {
    pub fn new(wake: Wake) -> Self {
        Self(wake)
    }
}

impl VoiceInput for SystemMicrophone {
    fn start(&mut self, order: VoiceOrder, cutoff: Cutoff) -> Box<dyn VoiceRun> {
        let VoiceOrder { folders, rules } = order;
        Box::new(Recorder::start(folders, rules, cutoff, self.0.clone()))
    }
}

impl VoiceRun for Recorder {
    fn phase(&self) -> RecordingPhase {
        Recorder::phase(self)
    }

    fn is_microphone_open(&self) -> bool {
        Recorder::is_microphone_open(self)
    }

    fn light(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        Arc::new(Recorder::light(self))
    }

    fn lost(&self) -> LostSound {
        Recorder::lost(self)
    }

    fn left(&self) -> Vec<PathBuf> {
        Recorder::left(self)
    }

    fn peaks_after(&self, known: usize) -> Vec<f32> {
        Recorder::peaks_after(self, known)
    }

    fn finish(&self) {
        Recorder::finish(self);
    }

    fn abandon(&self) {
        Recorder::abandon(self);
    }
}

#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    //! Микрофон, которым управляет тест.
    use super::*;
    use media_engine::error::EngineError;
    use std::{
        collections::HashMap,
        sync::{Mutex, MutexGuard},
    };

    pub struct FakeMicrophoneState {
        pub phase: RecordingPhase,
        pub peaks: Vec<f32>,
        /// Чем ответить на просьбу закончить.
        pub on_finish: Option<RecordingPhase>,
        /// Файлы всех начатых записей.
        pub started: Vec<PathBuf>,
        /// Как просили писать последнюю.
        pub order: Option<VoiceOrder>,
        pub lost: LostSound,
        /// Что осталось под рабочими именами.
        pub left: Vec<PathBuf>,
        /// Устройство не отпускает: закрыть его велели, а оно ещё слушает.
        pub holds_on: bool,
        /// Диск ещё не дал завести файл, и до устройства дело не дошло.
        pub is_disk_stuck: bool,
        /// Устройство включали: последнее слово перед этим было «можно».
        pub was_opened: bool,
        /// Закрыть микрофон велели.
        pub is_asked_to_close: bool,
        /// Чем последнюю запись обрывают со стороны.
        pub cutoff: Cutoff,
        /// Сколько записей начинали.
        pub runs: usize,
        /// Чем кончились прежние записи, по номеру с первого. О ком ничего не сказано, те ещё дописываются, и микрофона у них уже нет.
        pub former: HashMap<usize, RecordingPhase>,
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
                order: None,
                lost: LostSound::default(),
                left: Vec::new(),
                holds_on: false,
                is_disk_stuck: false,
                was_opened: false,
                is_asked_to_close: false,
                cutoff: Cutoff::never(),
                runs: 0,
                former: HashMap::new(),
            })))
        }
    }

    impl FakeMicrophone {
        pub fn state(&self) -> MutexGuard<'_, FakeMicrophoneState> {
            self.0.lock().unwrap()
        }

        /// Дошло ли до устройства. Спрашивают о разрешении в этот миг, как и настоящий поток микрофона, и тоже без замка.
        fn reaches_the_device(&self) -> bool {
            let state = self.state();
            if state.was_opened || state.is_disk_stuck || state.phase != RecordingPhase::Opening {
                return !state.is_disk_stuck;
            }
            let cutoff = state.cutoff.clone();
            drop(state);
            let word = cutoff.allows_opening();
            let mut state = self.state();
            match word {
                Ok(()) => state.was_opened = true,
                Err(error) => state.phase = RecordingPhase::Failed(error),
            }
            state.was_opened
        }

        pub fn is_microphone_open(&self) -> bool {
            if !self.reaches_the_device() {
                return self.state().holds_on;
            }
            // Настоящий спрашивает из своего потока; здесь спрашивают, когда смотрят, и без замка: ответ ходит в ядро.
            let cutoff = self.state().cutoff.clone();
            let is_cut = cutoff.is_due();
            let state = self.state();
            let is_going = matches!(
                state.phase,
                RecordingPhase::Opening | RecordingPhase::Recording
            );
            state.holds_on || (is_going && !state.is_asked_to_close && !is_cut)
        }
    }

    impl VoiceInput for FakeMicrophone {
        fn start(&mut self, order: VoiceOrder, cutoff: Cutoff) -> Box<dyn VoiceRun> {
            let mut state = self.state();
            state.cutoff = cutoff;
            state.peaks.clear();
            state.lost = LostSound::default();
            state.left.clear();
            state.is_asked_to_close = false;
            state.was_opened = false;
            state.runs += 1;
            let folder = order.folders.usual.clone();
            let path = folder.join(format!("Voice {}.wav", state.started.len() + 1));
            // Настоящая запись сразу занимает имя на диске.
            let created = std::fs::create_dir_all(&folder);
            state.phase = match created.and_then(|()| std::fs::write(&path, b"")) {
                Ok(()) => {
                    state.started.push(path.clone());
                    RecordingPhase::Opening
                }
                Err(error) => RecordingPhase::Failed(EngineError::Output {
                    path: folder,
                    reason: error.to_string(),
                }),
            };
            state.order = Some(order);
            Box::new(FakeRun {
                microphone: self.clone(),
                number: state.runs,
                file: path,
            })
        }
    }

    /// Одна запись. Пока не начали следующую, состояние микрофона — это она.
    struct FakeRun {
        microphone: FakeMicrophone,
        number: usize,
        file: PathBuf,
    }

    impl FakeRun {
        fn state(&self) -> MutexGuard<'_, FakeMicrophoneState> {
            self.microphone.state()
        }
    }

    impl VoiceRun for FakeRun {
        fn phase(&self) -> RecordingPhase {
            self.microphone.reaches_the_device();
            let state = self.state();
            if state.runs == self.number {
                return state.phase.clone();
            }
            let ended = state.former.get(&self.number);
            ended.cloned().unwrap_or(RecordingPhase::Recording)
        }

        fn is_microphone_open(&self) -> bool {
            // Микрофон один, и он у последней записи.
            let is_latest = self.state().runs == self.number;
            is_latest && self.microphone.is_microphone_open()
        }

        fn light(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
            let (microphone, number) = (self.microphone.clone(), self.number);
            Arc::new(move || microphone.state().runs == number && microphone.is_microphone_open())
        }

        fn lost(&self) -> LostSound {
            self.state().lost
        }

        fn left(&self) -> Vec<PathBuf> {
            self.state().left.clone()
        }

        fn peaks_after(&self, known: usize) -> Vec<f32> {
            let state = self.state();
            state.peaks.get(known..).unwrap_or_default().to_vec()
        }

        fn finish(&self) {
            let mut state = self.state();
            state.is_asked_to_close = true;
            if let Some(answer) = state.on_finish.take() {
                state.phase = answer;
            }
        }

        fn abandon(&self) {
            let mut state = self.state();
            state.is_asked_to_close = true;
            std::fs::remove_file(&self.file).unwrap();
        }
    }
}
