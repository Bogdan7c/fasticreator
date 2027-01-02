//! Распознавание для проверок окна: ничего не считает, ход работы задаёт тест. Копия указывает на то же самое: одна у приложения, другая у теста.
use super::*;
use media_engine::transcript::Transcripts;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub listener: Listener,
    pub needs: Vec<SpeechNeed>,
    pub reach: Reach,
    pub files: Vec<SeenFile>,
}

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
    /// Не отвечает он и тем, кто спросит теперь.
    pub is_stuck_for_new: bool,
    /// Сколько раз о файлах спрашивали.
    pub looks: usize,
    /// Расслышанное ещё и записывают, как настоящее, пока есть куда.
    pub writes: bool,
    /// Сколько раз записали.
    pub written: usize,
    /// Падает ли слух, едва начав.
    pub crashes: bool,
    /// Сколько раз садились слушать.
    pub sat_down: usize,
    /// Что происходит сразу после того, как прочли текст: так видно, что прочитанное врозь расходится.
    pub after_look: Option<Box<dyn FnOnce() + Send>>,
    /// У кого сейчас дело.
    turn: Option<ListeningTurn>,
}

impl Default for SpeechState {
    fn default() -> Self {
        Self {
            wanted: Vec::new(),
            transcripts: Transcripts::default(),
            progress: None,
            at_once: None,
            lost: Vec::new(),
            replaced: 0,
            is_stuck: false,
            is_stuck_for_new: true,
            looks: 0,
            writes: false,
            written: 0,
            crashes: false,
            sat_down: 0,
            after_look: None,
            turn: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct FakeSpeech {
    state: Arc<Mutex<SpeechState>>,
    /// Чья очередь, считает настоящий слух: правило это его.
    turns: Hearing,
}

impl FakeSpeech {
    pub fn state(&self) -> MutexGuard<'_, SpeechState> {
        self.state.lock().unwrap()
    }
}

impl SpeechListening for FakeSpeech {
    /// Файлов у проверки нет, а слушают их так, будто они есть.
    fn look_at(&self, source: &Path) -> Option<SeenFile> {
        self.state().looks += 1;
        // Кто застал диск мёртвым, ждёт, пока он не оживёт для всех; кто пришёл позже — может и пройти.
        let is_caught = self.state().is_stuck && self.state().is_stuck_for_new;
        while is_caught && self.state().is_stuck {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let state = self.state();
        let is_here = !state.lost.iter().any(|lost| lost == source);
        is_here.then(|| SeenFile::pretend(source, state.replaced))
    }

    fn begin(&self) -> ListeningTurn {
        let turn = self.turns.begin();
        self.state().turn = Some(turn);
        turn
    }

    fn want(
        &self,
        turn: ListeningTurn,
        listener: Listener,
        (needs, files): (Vec<SpeechNeed>, Vec<SeenFile>),
        reach: Reach,
    ) -> bool {
        let mut state = self.state();
        if state.turn != Some(turn) {
            return false;
        }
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
        true
    }

    fn stop(&self) {
        let mut state = self.state();
        state.progress = None;
        state.turn = None;
        // Настоящее ухо забывает и услышанное: на диске оно остаётся.
        state.transcripts = Transcripts::default();
    }

    fn heard(&self) -> HeardSpeech {
        let mut state = self.state();
        let seen = HeardSpeech {
            transcripts: state.transcripts.clone(),
            progress: state.progress.clone(),
        };
        let then = state.after_look.take();
        drop(state);
        if let Some(then) = then {
            then();
        }
        seen
    }

    fn progress(&self) -> Option<SpeechProgress> {
        self.state().progress.clone()
    }

    /// Слушает, пока проверка не скажет, чем кончилось. За готовым ходят на диск, а он отвечает сразу.
    fn listen(
        &self,
        turn: ListeningTurn,
        means: &ListeningMeans<'_>,
        watch: &mut dyn FnMut(Sign) -> bool,
    ) -> bool {
        self.state().sat_down += 1;
        let crashes = self.state().crashes;
        assert!(!crashes, "так падает слух");
        let is_ours = || self.state().turn == Some(turn);
        let is_on_disk = || {
            let state = self.state();
            let last = state.wanted.last();
            last.is_some_and(|last| last.reach == Reach::Stored)
        };
        while is_ours() && !is_on_disk() {
            let share = match self.progress() {
                None => 0.0,
                Some(SpeechProgress::Working(share)) => share,
                Some(_) => {
                    if self.state().writes {
                        (means.on_shelf)(&mut || self.state().written += 1);
                    }
                    return is_ours();
                }
            };
            let sign = Sign {
                share,
                is_alive: true,
            };
            if !watch(sign) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        is_ours()
    }
}
