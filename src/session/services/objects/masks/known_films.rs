//! Что служба помнит о масках и накидках: какие есть в открытых ветках и как идёт каждая.
//!
//! Работу, которую никто не просил, в списке работ человеку не показывают, а знать о ней надо: маска, которой нет, на кадре видна. Поэтому ход лежит здесь. Окно спрашивает о нём в
//! каждом кадре, программа — чтением, и ни диска, ни замка ядра за этим нет.
//!
//! Одну и ту же маску показывают разные клипы и разные ветки, а считают её один раз. Поэтому ход помнят у плёнки, а маски на неё ссылаются.
use crate::model::ids::{ClipId, MaskId};
use kernel::{ProjectTurn, Waker};
use media_engine::error::EngineError;
use protocol::VariantId;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Чаще этого о ходе не рассказывают. Не настройка: глаз и так видит, что маска растёт, а каждый рассказ — это заново собранный монтаж.
const TELLS_EVERY: Duration = Duration::from_millis(400);

/// Отпечаток плёнки: из чего, чем и на каком отрезке её делают. Два одинаковых — одна и та же работа.
pub(in crate::session) type Print = u64;

/// Как идёт одна маска или накидка.
#[derive(Clone, Debug, PartialEq)]
pub enum FilmState {
    /// Никто за неё не возьмётся, пока не попросят.
    Waiting,
    /// Возьмутся сами, но очередь ещё не дошла.
    Queued,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    Failed(EngineError),
}

/// Что ищут в памяти: маска клипа или, без неё, накидка перед ним.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FilmOf {
    pub variant: VariantId,
    pub clip: ClipId,
    pub mask: Option<MaskId>,
}

/// Почему за плёнку взялись.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cause {
    Asked,
    Ahead,
}

/// Маска или накидка открытой ветки.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Named {
    pub of: FilmOf,
    /// `None` — сейчас её никто не показывает.
    pub film: Option<Print>,
    /// Возьмутся ли за неё сами.
    pub is_next: bool,
}

/// Память. Копия — та же самая.
#[derive(Clone)]
pub struct KnownFilms(Arc<Memory>);

struct Memory {
    films: Mutex<Films>,
    /// Растёт, когда на кадре может стать видно больше.
    grown: AtomicU64,
    /// Видна ли плёнка, пока её ещё делают.
    is_seen_early: bool,
    /// Кого будить. Окно у программы одно.
    window: OnceLock<Waker>,
}

#[derive(Default)]
struct Films {
    project: Option<ProjectTurn>,
    named: Vec<Named>,
    states: HashMap<Print, Known>,
    /// Плёнки в руках у работ. Об их ходе помнят, даже когда служба такой уже не называет.
    in_work: Vec<Print>,
    /// Маски, которые человек велел вырезать, хотя сами за них не берутся.
    asked: HashSet<FilmOf>,
    /// И те, которые он остановил, хотя сами за них взялись бы.
    stopped: HashSet<FilmOf>,
    #[cfg(test)]
    rounds: u64,
}

struct Known {
    state: FilmState,
    /// С какого мига.
    since: Instant,
    /// Не вышло у работы, о которой просили. Сами после этого не пробуют: человек уже видит отказ и решает, повторять ли.
    is_left_to_ask: bool,
}

impl Known {
    fn now(state: FilmState) -> Self {
        Self {
            state,
            since: Instant::now(),
            is_left_to_ask: false,
        }
    }
}

impl KnownFilms {
    /// `is_seen_early` — растёт ли готовое на глазах.
    pub(super) fn new(is_seen_early: bool) -> Self {
        Self(Arc::new(Memory {
            films: Mutex::default(),
            grown: AtomicU64::new(0),
            is_seen_early,
            window: OnceLock::new(),
        }))
    }

    fn films(&self) -> MutexGuard<'_, Films> {
        // Под замком только списки: паника соседа их не портит.
        self.0.films.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кому рассказывать о ходе.
    pub fn tells(&self, window: Waker) {
        let is_first = self.0.window.set(window).is_ok();
        debug_assert!(is_first, "окно у программы одно");
    }

    /// Другое число — на диске прибавилось готового, и картинку пора собрать заново.
    pub fn grown(&self) -> u64 {
        self.0.grown.load(Ordering::Acquire)
    }

    /// Как идёт она. `None` — о такой ещё не слышали.
    pub fn state_of(&self, project: ProjectTurn, of: FilmOf) -> Option<FilmState> {
        let films = self.films();
        let named = films.named.iter().find(|own| own.of == of)?;
        (films.project == Some(project)).then(|| films.state(named))
    }

    /// Все, что служба знает на этом клипе, вместе с ходом.
    pub(super) fn on_clip(
        &self,
        project: ProjectTurn,
        (variant, clip): (VariantId, ClipId),
    ) -> Vec<(FilmOf, FilmState)> {
        let films = self.films();
        if films.project != Some(project) {
            return Vec::new();
        }
        let own = films.named.iter();
        let own = own.filter(|own| (own.of.variant, own.of.clip) == (variant, clip));
        own.map(|own| (own.of, films.state(own))).collect()
    }

    /// Человек велел: за эту берутся, даже если сразу после щелчка считать не просили, и раньше остальных. Держится это, пока он не остановит её сам: поправил маску — считают и правку.
    pub fn ask_for(&self, of: FilmOf) {
        let mut films = self.films();
        films.stopped.remove(&of);
        films.asked.insert(of);
    }

    /// Человек остановил: сами за неё больше не берутся, пока не попросит снова.
    pub fn take_back(&self, of: FilmOf) {
        let mut films = self.films();
        films.asked.remove(&of);
        films.stopped.insert(of);
    }

    pub(super) fn is_stopped(&self, of: FilmOf) -> bool {
        self.films().stopped.contains(&of)
    }

    pub(super) fn is_asked(&self, of: FilmOf) -> bool {
        self.films().asked.contains(&of)
    }

    /// Что есть в открытых ветках теперь. Чего здесь нет, о том больше не помнят.
    pub(super) fn names(&self, project: ProjectTurn, named: Vec<Named>) {
        let is_told = {
            let mut films = self.films();
            let is_same = films.project == Some(project) && films.named == named;
            if films.project != Some(project) {
                films.asked.clear();
                films.stopped.clear();
            }
            films.project = Some(project);
            #[cfg(test)]
            {
                films.rounds += 1;
            }
            let films = &mut *films;
            let known: HashSet<Print> = named.iter().filter_map(|own| own.film).collect();
            let in_work = &films.in_work;
            films
                .states
                .retain(|film, _| known.contains(film) || in_work.contains(film));
            let has = |of: &FilmOf| named.iter().any(|own| own.of == *of);
            films.asked.retain(has);
            films.stopped.retain(has);
            films.named = named;
            !is_same
        };
        if is_told {
            self.wake();
        }
    }

    /// Почему она не вышла, если за неё взялись другие, пока эта работа ждала своей очереди: просьба человека и собственный почин службы приходят вместе, а пробовать дважды подряд
    /// незачем.
    pub(super) fn failure_since(&self, film: Print, ordered: Instant) -> Option<EngineError> {
        let films = self.films();
        let known = films.states.get(&film)?;
        match &known.state {
            FilmState::Failed(error) if known.since > ordered => Some(error.clone()),
            _ => None,
        }
    }

    /// Просили — и не вышло: берутся снова только по новой просьбе.
    pub(super) fn is_left_to_ask(&self, film: Print) -> bool {
        let films = self.films();
        let known = films.states.get(&film);
        known.is_some_and(|known| known.is_left_to_ask)
    }

    /// Работа берётся за плёнку. `cause` — почему: ей велели или она сама.
    pub(super) fn begin(&self, film: Print, cause: Cause) -> OwnFilm {
        {
            let mut films = self.films();
            films.in_work.push(film);
            films
                .states
                .insert(film, Known::now(FilmState::Working(0.0)));
        }
        self.wake();
        OwnFilm {
            film,
            cause,
            known: self.clone(),
            told_at: Mutex::new(Instant::now()),
        }
    }

    /// Сколько раз службу уже спросили, чего ей не хватает.
    #[cfg(test)]
    pub fn rounds(&self) -> u64 {
        self.films().rounds
    }

    /// На диске прибавилось готового.
    #[cfg(test)]
    pub fn has_grown(&self) {
        self.grow();
        self.wake();
    }

    fn wake(&self) {
        if let Some(window) = self.0.window.get() {
            window.wake();
        }
    }

    fn grow(&self) {
        self.0.grown.fetch_add(1, Ordering::AcqRel);
    }
}

impl Films {
    fn state(&self, named: &Named) -> FilmState {
        let state = named.film.and_then(|film| self.states.get(&film));
        match state {
            Some(known) => known.state.clone(),
            None if named.is_next => FilmState::Queued,
            None => FilmState::Waiting,
        }
    }
}

/// Плёнка в руках одной работы. Отпустили, не сказав, чем кончилось, — о ней забывают: возьмутся снова.
pub(super) struct OwnFilm {
    film: Print,
    cause: Cause,
    known: KnownFilms,
    told_at: Mutex<Instant>,
}

impl OwnFilm {
    /// Готова такая доля.
    pub fn report(&self, share: f32) {
        self.known
            .films()
            .states
            .insert(self.film, Known::now(FilmState::Working(share)));
        let is_due = {
            let mut told_at = self.told_at.lock().unwrap_or_else(PoisonError::into_inner);
            let is_due = told_at.elapsed() >= TELLS_EVERY;
            if is_due {
                *told_at = Instant::now();
            }
            is_due
        };
        if is_due {
            if self.known.0.is_seen_early {
                self.known.grow();
            }
            self.known.wake();
        }
    }

    /// Кончили.
    pub fn end(self, outcome: &Result<(), EngineError>) {
        let state = match outcome {
            Ok(()) => FilmState::Ready,
            Err(error) => FilmState::Failed(error.clone()),
        };
        let is_ready = state == FilmState::Ready;
        let known = Known {
            is_left_to_ask: !is_ready && self.cause == Cause::Asked,
            ..Known::now(state)
        };
        self.known.films().states.insert(self.film, known);
        if is_ready || self.known.0.is_seen_early {
            self.known.grow();
        }
    }
}

impl Drop for OwnFilm {
    fn drop(&mut self) {
        {
            let mut films = self.known.films();
            let place = films.in_work.iter().position(|own| *own == self.film);
            if let Some(place) = place {
                films.in_work.swap_remove(place);
            }
            let state = films.states.get(&self.film).map(|known| &known.state);
            if matches!(state, Some(FilmState::Working(_))) {
                films.states.remove(&self.film);
            }
        }
        self.known.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: ProjectTurn = ProjectTurn::FIRST;

    fn of(mask: u64) -> FilmOf {
        FilmOf {
            variant: VariantId::MAIN,
            clip: ClipId::from_value(1),
            mask: Some(MaskId::from_value(mask)),
        }
    }

    fn named(mask: u64, film: Option<Print>, is_next: bool) -> Named {
        Named {
            of: of(mask),
            film,
            is_next,
        }
    }

    /// Две маски одной плёнки идут вместе. Кончилось — помнят, пока её называют; бросили на полпути — она снова ждёт своей очереди.
    #[test]
    fn masks_of_one_film_share_its_progress() {
        let known = KnownFilms::new(true);
        let state = |mask| known.state_of(PROJECT, of(mask));
        let all = || {
            vec![
                named(1, Some(7), true),
                named(2, Some(7), true),
                named(3, Some(8), false),
                named(4, None, true),
            ]
        };
        known.names(PROJECT, all());
        assert_eq!(state(1), Some(FilmState::Queued));
        assert_eq!(state(3), Some(FilmState::Waiting));
        assert_eq!(state(5), None);
        let own = known.begin(7, Cause::Ahead);
        own.report(0.25);
        assert_eq!(state(1), Some(FilmState::Working(0.25)));
        assert_eq!(state(2), Some(FilmState::Working(0.25)));
        drop(own);
        assert_eq!(state(2), Some(FilmState::Queued), "за неё возьмутся снова");
        let before = known.grown();
        known.begin(7, Cause::Ahead).end(&Ok(()));
        assert_eq!(state(1), Some(FilmState::Ready));
        assert_eq!(known.grown(), before + 1);
        known.names(PROJECT, all());
        assert_eq!(state(1), Some(FilmState::Ready), "о готовой помнят");
        let (failure, before_failure) = (EngineError::NothingToTrack, Instant::now());
        known.begin(8, Cause::Ahead).end(&Err(failure.clone()));
        assert_eq!(state(3), Some(FilmState::Failed(failure.clone())));
        assert_eq!(known.failure_since(8, before_failure), Some(failure));
        assert_eq!(known.failure_since(8, Instant::now()), None);
        assert_eq!(known.failure_since(7, before_failure), None);
        assert!(!known.is_left_to_ask(8), "сама попробует и снова");
        let asked = known.begin(8, Cause::Asked);
        asked.end(&Err(EngineError::NothingToTrack));
        assert!(known.is_left_to_ask(8));
        drop(known.begin(8, Cause::Asked));
        assert!(!known.is_left_to_ask(8), "новая просьба, новая попытка");
        // Перестали называть — забыли.
        known.names(PROJECT, vec![named(1, Some(9), true)]);
        known.names(PROJECT, all());
        assert_eq!(state(1), Some(FilmState::Queued));
    }

    /// Готовое, которого до конца не видно, картинку раньше времени не дёргает; а просьбу человека помнят, пока маска есть.
    #[test]
    fn what_is_seen_only_whole_does_not_disturb_the_picture() {
        let known = KnownFilms::new(false);
        let own = known.begin(1, Cause::Ahead);
        *own.told_at.lock().unwrap() = Instant::now() - TELLS_EVERY;
        own.report(0.5);
        assert_eq!(known.grown(), 0);
        own.end(&Ok(()));
        assert_eq!(known.grown(), 1);
        known
            .begin(1, Cause::Ahead)
            .end(&Err(EngineError::SurfaceChanges));
        assert_eq!(known.grown(), 1, "и неудача тоже");

        known.names(PROJECT, vec![named(1, None, false), named(2, None, false)]);
        known.ask_for(of(1));
        known.ask_for(of(2));
        known.names(PROJECT, vec![named(1, None, false)]);
        assert!(known.is_asked(of(1)) && !known.is_asked(of(2)));
        known.take_back(of(1));
        assert!(!known.is_asked(of(1)) && known.is_stopped(of(1)));
        known.ask_for(of(1));
        assert!(known.is_asked(of(1)) && !known.is_stopped(of(1)));
    }
}
