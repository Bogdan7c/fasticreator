//! Распознавание для проверок окна: ничего не считает, ход работы задаёт тест. Копия указывает на то же самое: одна у приложения, другая у теста.
use super::*;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub listener: Listener,
    pub needs: Vec<SpeechNeed>,
    pub reach: Reach,
    pub files: Vec<SeenFile>,
}

#[derive(Default)]
pub struct SpeechState {
    /// Все заказы по порядку.
    pub wanted: Vec<Wanted>,
    pub transcripts: Transcripts,
    pub progress: Option<SpeechProgress>,
    /// Чем сразу кончается любой заказ. `None` — чем он кончится, скажет `progress`.
    pub at_once: Option<SpeechProgress>,
    /// Файлы, которых на месте нет.
    pub lost: Vec<PathBuf>,
    /// Сколько раз файлы заменили другими под тем же именем.
    pub replaced: u64,
    /// Диск не отвечает, лежит ли файл на месте.
    pub is_stuck: bool,
    /// Сколько раз о файлах спрашивали.
    pub looks: usize,
    /// Расслышанное ещё и записывают, как настоящее, пока есть куда.
    pub writes: bool,
    /// Сколько раз записали.
    pub written: usize,
}

#[derive(Clone, Default)]
pub struct FakeSpeech(Arc<Mutex<SpeechState>>);

impl FakeSpeech {
    pub fn state(&self) -> MutexGuard<'_, SpeechState> {
        self.0.lock().unwrap()
    }
}

impl SpeechListening for FakeSpeech {
    /// Файлов у проверки нет, а слушают их так, будто они есть.
    fn look_at(&self, source: &Path) -> Option<SeenFile> {
        self.state().looks += 1;
        while self.state().is_stuck {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let state = self.state();
        let is_here = !state.lost.iter().any(|lost| lost == source);
        is_here.then(|| SeenFile::pretend(source, state.replaced))
    }

    fn want(
        &self,
        listener: Listener,
        (needs, files): (Vec<SpeechNeed>, Vec<SeenFile>),
        reach: Reach,
    ) {
        let mut state = self.state();
        state.wanted.push(Wanted {
            listener,
            needs,
            reach,
            files,
        });
        // Новый заказ стирает прежнюю неудачу, как и у настоящего.
        if matches!(state.progress, Some(SpeechProgress::Failed(_))) {
            state.progress = None;
        }
        if let Some(end) = state.at_once.clone() {
            state.progress = Some(end);
        }
    }

    fn stop(&self) {
        self.state().progress = None;
    }

    fn transcripts(&self) -> Transcripts {
        self.state().transcripts.clone()
    }

    fn progress(&self) -> Option<SpeechProgress> {
        self.state().progress.clone()
    }

    /// Слушает, пока проверка не скажет, чем кончилось. За готовым ходят на диск, а он отвечает сразу.
    fn listen(&self, means: &ListeningMeans<'_>, watch: &mut dyn FnMut(Sign) -> bool) {
        let is_on_disk = || {
            let state = self.state();
            let last = state.wanted.last();
            last.is_some_and(|last| last.reach == Reach::Stored)
        };
        while !is_on_disk() {
            let share = match self.progress() {
                None => 0.0,
                Some(SpeechProgress::Working(share)) => share,
                Some(_) => {
                    if self.state().writes {
                        (means.on_shelf)(&mut || self.state().written += 1);
                    }
                    return;
                }
            };
            let sign = Sign {
                share,
                is_alive: true,
            };
            if !watch(sign) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
