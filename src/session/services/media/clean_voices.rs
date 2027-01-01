//! Что уже вычищено, что чистят прямо сейчас и с чем не вышло. Память одна у службы, окна и чтения.
use super::cache::CacheShelf;
use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    engine::{
        cache_care::CacheKind,
        voice_cleaning::{Voice, VoiceToClean},
    },
    model::ids::ClipId,
    session::works::underway::Underway,
};
use kernel::ProjectTurn;
use media_engine::{error::EngineError, timeline::VoiceFile};
use protocol::{Refusal, VariantId};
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

/// Голоса и клипы, каждый в своей ветке, которым велено их чистить.
pub(super) type Asked = HashMap<Voice, HashSet<(VariantId, ClipId)>>;

/// Почему не вышло и какие клипы с тех пор об этом голосе больше не просят. Вернулся такой — человек выключил очистку и включил снова: это новая попытка, даже если тот же файл
/// всё это время нужен и другому клипу.
struct Failure {
    why: Refusal,
    left: HashSet<(VariantId, ClipId)>,
}

#[derive(Default)]
struct Known {
    /// В каком проекте это узнали. Пока его не меняли, файл на полке считают прежним и на диск за ним не ходят.
    project: OfProject,
    /// Номер полки, на которой это готовое лежит. У полки он стал другим — её очистили.
    era: u64,
    ready: HashSet<Place>,
    /// Каким клипам нужен каждый голос.
    asked: Asked,
    /// Голоса, с которыми не вышло. Пока клипы просят то же самое, повторять незачем.
    failed: HashMap<Voice, Failure>,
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
        // Попросили снова прямо сейчас — прежняя неудача уже не ответ.
        let is_in_work = known
            .current
            .as_ref()
            .is_some_and(|((voice, _), _)| *voice == need.voice);
        if let Some(failure) = known.failed.get(&need.voice).filter(|_| !is_in_work) {
            return CleaningProgress::Failed(failure.why.clone());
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

    /// Сколько клипов просят чистый голос, насколько это видела служба. Правку она замечает не сразу, а две подряд может увидеть как одну.
    #[cfg(test)]
    pub fn clips_seen(&self) -> usize {
        self.known().asked.values().map(HashSet::len).sum()
    }

    /// Открыт этот проект: неудачи и просьбы прежнего забыты.
    pub(super) fn opens(&self, project: ProjectTurn) {
        // Опоздавшему здесь и делать больше нечего.
        let _ = self.known().turns_to(project);
    }

    /// Начинает разговор о проекте, где чистить велено эти голоса. Неудачи с остальными забывают, а с этими — когда очистку у какого-нибудь клипа включили заново.
    pub(super) fn turn_to(&self, project: ProjectTurn, asked: Asked) {
        let mut known = self.known();
        if !known.turns_to(project) {
            return;
        }
        let Known {
            asked: former,
            failed,
            ..
        } = &mut *known;
        let nobody = HashSet::new();
        let mut asked_again = HashSet::new();
        for (voice, failure) in failed {
            let now = asked.get(voice).unwrap_or(&nobody);
            let before = former.get(voice).unwrap_or(&nobody);
            failure.left.extend(before.difference(now));
            if now.is_empty() || !failure.left.is_disjoint(now) {
                asked_again.insert(voice.clone());
            }
        }
        known.give_another_chance(|voice| asked_again.contains(voice));
        known.asked = asked;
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

    /// `project` — для которого чистят. Открыт уже другой — о нём эта доля не говорит.
    pub(super) fn is_at(
        &self,
        project: Option<ProjectTurn>,
        voice: &Voice,
        minute: u64,
        share: f32,
    ) {
        let mut known = self.known();
        if !known.project.is_former(project) {
            known.current = Some(((voice.clone(), minute), share));
        }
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

    /// `project` — для которого чистили. Открыт уже другой — о нём эта неудача не говорит.
    pub(super) fn has_failed(
        &self,
        project: Option<ProjectTurn>,
        voice: &Voice,
        refusal: &Refusal,
    ) {
        let mut known = self.known();
        if known.project.is_former(project) {
            return;
        }
        known.current.take_if(|((own, _), _)| own == voice);
        let failure = Failure {
            why: refusal.clone(),
            left: HashSet::new(),
        };
        known.failed.insert(voice.clone(), failure);
    }

    /// За такой голос сами больше не возьмутся. О какой неудаче сказала сама работа, то и остаётся: она знает больше.
    pub(super) fn is_given_up(&self, is_own: impl Fn(&Voice) -> bool, why: &Refusal) {
        let lost: Vec<_> = {
            let known = self.known();
            let all = known.asked.keys().filter(|voice| is_own(voice));
            all.filter(|voice| !known.failed.contains_key(voice))
                .cloned()
                .collect()
        };
        // Что просят, помнят только о нынешнем проекте.
        lost.iter()
            .for_each(|voice| self.has_failed(None, voice, why));
    }
}

impl Known {
    /// Переходит на `project`, забывая прежнее. `false` — спрашивающий опоздал, и не изменилось ничего.
    #[must_use = "опоздавшему память менять нельзя"]
    fn turns_to(&mut self, project: ProjectTurn) -> bool {
        let mut turned_to = self.project;
        match turned_to.turn_to(project) {
            Turned::Same => {}
            Turned::Late => return false,
            Turned::First | Turned::Newer => {
                *self = Self {
                    project: turned_to,
                    era: self.era,
                    ..Self::default()
                };
            }
        }
        true
    }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::works::{Afresh, of_project::two_turns};
    use crate::{engine::cache_care::CacheCare, test_support::TempDir};

    /// Опоздавший со своим прежним проектом не стирает ни просьб нового, ни его готового.
    #[test]
    fn a_late_round_about_the_former_project_forgets_nothing() {
        let (former, newer) = two_turns();
        let folder = TempDir::new("clean-voices-late");
        let care = CacheCare::of(folder.path().join("cache"));
        let voices = CleanVoices::new(CacheShelf::new(&care, Afresh::default()));
        let voice = Voice {
            source: folder.file("voice.wav"),
            channels: 2,
            revision: 0,
        };
        let asked = Asked::from([(voice, HashSet::new())]);
        voices.turn_to(newer, asked);
        voices.turn_to(former, Asked::default());
        voices.opens(former);
        let known = voices.known();
        assert!(known.project.is(newer));
        assert_eq!(known.asked.len(), 1);
    }
}
