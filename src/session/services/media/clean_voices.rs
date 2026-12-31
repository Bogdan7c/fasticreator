//! Что уже вычищено, что чистят прямо сейчас и с чем не вышло. Память одна у службы, окна и чтения.
use super::cache::CacheShelf;
use crate::{
    engine::{
        cache_care::CacheKind,
        voice_cleaning::{Voice, VoiceToClean},
    },
    session::works::underway::Underway,
};
use kernel::ProjectTurn;
use media_engine::{error::EngineError, timeline::VoiceFile};
use protocol::Refusal;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Почему минута осталась как была.
pub enum NotCleaned {
    /// Чистить нечем: видеокарты здесь нет.
    Refused(Refusal),
    /// Не прочитался файл, не сработала сеть или велели бросить.
    Engine(EngineError),
}

/// Кладёт вычищенное на полку. Отдельно от чистки: полку занимают только на этот миг.
pub type Keep = Box<dyn FnOnce() -> Result<(), EngineError>>;

/// Чистит одну минуту файла. Доля идёт в ответ, а он говорит, нужна ли минута ещё.
pub type Cleaner = Arc<
    dyn Fn(&Underway<'_>, &VoiceFile, u64, &mut dyn FnMut(f32) -> bool) -> Result<Keep, NotCleaned>
        + Send
        + Sync,
>;

/// Как идёт очистка клипа.
#[derive(Clone, Debug, PartialEq)]
pub enum CleaningProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(Refusal),
}

/// Минута файла.
type Place = (Voice, u64);

#[derive(Default)]
struct Known {
    /// В каком проекте это узнали. Пока его не меняли, файл на полке считают прежним и на диск за ним не ходят.
    project: Option<ProjectTurn>,
    /// Номер полки, на которой это готовое лежит. У полки он стал другим — её очистили.
    era: u64,
    ready: HashSet<Place>,
    /// Голоса, с которыми не вышло. Пока клип просит то же самое, повторять незачем.
    failed: HashMap<Voice, Refusal>,
    /// Который раз за них берутся: выключили очистку и включили снова — попробуют ещё.
    attempts: HashMap<Voice, u64>,
    /// Что чистят прямо сейчас и какая доля готова.
    current: Option<(Place, f32)>,
}

/// Копия — та же самая память.
#[derive(Clone)]
pub struct CleanVoices {
    known: Arc<Mutex<Known>>,
    cache: CacheShelf,
}

impl CleanVoices {
    pub fn new(cache: CacheShelf) -> Self {
        Self {
            known: Arc::default(),
            cache,
        }
    }

    /// Стёртого с полки здесь уже нет, а за то, что не вышло, возьмутся ещё раз.
    fn known(&self) -> MutexGuard<'_, Known> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let era = self.cache.era(CacheKind::CleanVoices);
        if known.era != era {
            known.era = era;
            known.ready.clear();
            known.give_another_chance(|_| true);
        }
        known
    }

    /// Как дела у клипа, которому нужно вот это. На диск не ходит: чего ещё не смотрели, то пока не готово.
    pub fn progress(&self, need: &VoiceToClean) -> CleaningProgress {
        let known = self.known();
        if let Some(refusal) = known.failed.get(&need.voice) {
            return CleaningProgress::Failed(refusal.clone());
        }
        let done = need.minutes.iter().map(|minute| {
            let place = (need.voice.clone(), *minute);
            match &known.current {
                _ if known.ready.contains(&place) => 1.0,
                Some((current, share)) if *current == place => *share,
                _ => 0.0,
            }
        });
        let share = done.sum::<f32>() / need.minutes.len().max(1) as f32;
        if share >= 1.0 {
            CleaningProgress::Ready
        } else {
            CleaningProgress::Working(share)
        }
    }

    /// Со сколькими голосами не вышло.
    #[cfg(test)]
    pub fn failures(&self) -> usize {
        self.known().failed.len()
    }

    /// Начинает разговор о проекте, где чистить велено эти голоса. Неудачи с остальными забывают.
    pub(super) fn turn_to(&self, project: ProjectTurn, asked: &HashSet<Voice>) {
        let mut known = self.known();
        if known.project != Some(project) {
            *known = Known {
                project: Some(project),
                era: known.era,
                ..Known::default()
            };
        }
        known.give_another_chance(|voice| !asked.contains(voice));
    }

    /// Который раз за этот голос берутся. `None` — уже не вышло.
    pub(super) fn attempt_at(&self, voice: &Voice) -> Option<u64> {
        let known = self.known();
        let has_failed = known.failed.contains_key(voice);
        (!has_failed).then(|| known.attempts.get(voice).copied().unwrap_or_default())
    }

    /// Каких из этих минут ещё нет.
    pub(super) fn missing(&self, voice: &Voice, minutes: &[u64]) -> Vec<u64> {
        let known = self.known();
        let is_missing = |minute: &u64| !known.ready.contains(&(voice.clone(), *minute));
        minutes.iter().copied().filter(is_missing).collect()
    }

    pub(super) fn is_at(&self, voice: &Voice, minute: u64, share: f32) {
        self.known().current = Some(((voice.clone(), minute), share));
    }

    /// Начатое бросили.
    pub(super) fn has_stopped(&self) {
        self.known().current = None;
    }

    /// Минута лежит на полке. Говорят это, пока полка занята: иначе между взглядом и этим словом её могли очистить.
    pub(super) fn is_ready(&self, voice: &Voice, minute: u64) {
        let mut known = self.known();
        known.current = None;
        // Вышло теперь — о прежней неудаче говорить незачем.
        known.failed.remove(voice);
        known.ready.insert((voice.clone(), minute));
    }

    pub(super) fn has_failed(&self, voice: &Voice, refusal: &Refusal) {
        let mut known = self.known();
        known.current = None;
        known.failed.insert(voice.clone(), refusal.clone());
    }
}

impl Known {
    /// Забывает неудачи этих голосов: понадобятся — за них возьмутся снова.
    fn give_another_chance(&mut self, to: impl Fn(&Voice) -> bool) {
        let attempts = &mut self.attempts;
        self.failed.retain(|voice, _| {
            let again = to(voice);
            if again {
                *attempts.entry(voice.clone()).or_default() += 1;
            }
            !again
        });
    }
}
