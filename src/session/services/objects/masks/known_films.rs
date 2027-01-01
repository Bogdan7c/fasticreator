//! Что служба помнит о масках и накидках: какие есть в открытых ветках и как идёт каждая.
//!
//! Работу, которую никто не просил, в списке работ человеку не показывают, а знать о ней надо: маска, которой нет, на кадре видна. Поэтому ход лежит здесь. Окно спрашивает о нём в
//! каждом кадре, программа — чтением, и ни диска, ни замка ядра за этим нет.
//!
//! Одну и ту же маску показывают разные клипы и разные ветки, а считают её один раз. Поэтому ход помнят у плёнки, а маски на неё ссылаются.
use super::super::{
    card::{Card, CardVisit},
    replaced::Replaced,
};
use super::giving_way::Shelf;
use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    engine::cache_gate::Writing,
    model::ids::{ClipId, MaskId},
};
use kernel::{ProjectTurn, Waker};
use media_engine::error::{EngineError, NeuralFailure};
use protocol::{Revision, VariantId};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Чаще этого о ходе не рассказывают. Не настройка: глаз и так видит, что маска растёт, а каждый рассказ — это заново собранный монтаж.
const TELLS_EVERY: Duration = Duration::from_millis(400);

/// Сколько неудач помнить. Не настройка: это предел памяти, и до него не доходят и на огромном монтаже. Столько же помнит и тот, кто службу спрашивает.
const FAILURES_KEPT: usize = 65_536;

/// Столько раз за проект одну плёнку чинят сами. Не настройка: если испорченное возвращается и после этого, дело в диске, и новый счёт его не вылечит.
const MENDS_AT_MOST: u32 = 3;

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

/// Чего не хватило, чтобы взяться. Сама маска тут ни при чём.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lack {
    Networks,
    Card(CardVisit),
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
    shelf: Shelf,
    /// Растёт, когда на кадре может стать видно больше.
    grown: AtomicU64,
    /// Видна ли плёнка, пока её ещё делают.
    is_seen_early: bool,
    /// Кого будить. Окно у программы одно.
    window: OnceLock<Waker>,
    replaced: Replaced,
}

#[derive(Default)]
struct Films {
    /// Полка, какой её видели в последний раз.
    era: u64,
    project: OfProject,
    named: Vec<Named>,
    /// Какой каждую ветку видели, когда называли её плёнки. О монтаже новее ещё ничего не сказано, и молчание о нём — не ответ.
    looked: HashMap<VariantId, Revision>,
    states: HashMap<Print, Known>,
    /// Плёнки в руках у работ. Об их ходе помнят, даже когда служба такой уже не называет.
    in_work: Vec<Print>,
    /// Маски, которые человек велел вырезать, хотя сами за них не берутся.
    asked: HashSet<FilmOf>,
    /// И те, которые он остановил, хотя сами за них взялись бы.
    stopped: HashSet<FilmOf>,
    /// Которая по счёту попытка у плёнки. Прежний отказ к новой не относится: попросили заново или нашлось то, чего не хватало.
    turns: HashMap<Print, u64>,
    /// Показ наткнулся на кадр, который не прочесть: эти плёнки сверят целиком.
    suspects: HashSet<Print>,
    /// Сколько раз такую сверку пришлось кончить счётом.
    mends: HashMap<Print, u32>,
    /// Есть ли на чём считать: нет — сами не берутся.
    card: Card,
    #[cfg(test)]
    rounds: u64,
}

struct Known {
    state: FilmState,
    /// Номер полки, на которую легла готовая: полку очистили — готового больше нет.
    era: u64,
    /// С какого мига.
    since: Instant,
    /// Не вышло у работы, о которой просили. Сами после этого не пробуют: человек уже видит отказ и решает, повторять ли.
    is_left_to_ask: bool,
}

impl Known {
    fn now(state: FilmState) -> Self {
        Self {
            state,
            era: 0,
            since: Instant::now(),
            is_left_to_ask: false,
        }
    }
}

impl KnownFilms {
    /// `is_seen_early` — растёт ли готовое на глазах.
    pub(super) fn new(shelf: Shelf, is_seen_early: bool) -> Self {
        Self(Arc::new(Memory {
            films: Mutex::default(),
            shelf,
            grown: AtomicU64::new(0),
            is_seen_early,
            window: OnceLock::new(),
            replaced: Replaced::default(),
        }))
    }

    /// Ролики, которые заменили посреди счёта.
    pub(super) fn replaced(&self) -> &Replaced {
        &self.0.replaced
    }

    /// Всё, что сейчас верно. Готовое с очищенной полки забывают здесь же: чей бы вопрос ни был, «готово» о стёртом не услышит никто.
    fn films(&self) -> MutexGuard<'_, Films> {
        // Под замком только списки: паника соседа их не портит.
        let mut films = self.0.films.lock().unwrap_or_else(PoisonError::into_inner);
        films.forget_cleared(self.0.shelf.era());
        films
    }

    /// Полка, на которой лежат плёнки.
    pub(super) fn shelf(&self) -> &Shelf {
        &self.0.shelf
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
        films.project.is(project).then(|| films.state(named))
    }

    /// Осталось ли в ветке недоделанное, за которое никто не возьмётся: само оно на картинку не придёт.
    /// Пока хоть за что-то берутся, ответ — нет: чего именно не хватило кадру, рисовальщик не называет.
    pub fn is_left_undone(&self, project: ProjectTurn, variant: VariantId) -> bool {
        let films = self.films();
        if !films.project.is(project) {
            return false;
        }
        let own = films.named.iter().filter(|own| own.of.variant == variant);
        let mut undone = own
            .map(|own| films.state(own))
            .filter(|state| *state != FilmState::Ready)
            .peekable();
        let is_any = undone.peek().is_some();
        is_any && undone.all(|state| matches!(state, FilmState::Waiting | FilmState::Failed(_)))
    }

    /// Делают ли сейчас что-нибудь для этой ветки, или вот-вот возьмутся: кадр, которому чего-то не хватает, есть смысл подождать. Плёнка в руках у работы, пока о ней не рассказали всем:
    /// услышавший «нет» уже видит и готовое, и новый [`grown`](Self::grown).
    pub fn is_any_coming(&self, project: ProjectTurn, variant: VariantId) -> bool {
        let films = self.films();
        let is_coming = |own: &Named| {
            let is_in_work = own.film.is_some_and(|film| films.in_work.contains(&film));
            is_in_work || matches!(films.state(own), FilmState::Queued | FilmState::Working(_))
        };
        let mut own = films.named.iter().filter(|own| own.of.variant == variant);
        films.project.is(project) && own.any(is_coming)
    }

    /// Какими были ветки, по которым только что назвали плёнки.
    pub(super) fn has_named(
        &self,
        project: ProjectTurn,
        looked: impl Iterator<Item = (VariantId, Revision)>,
    ) {
        let mut films = self.films();
        if films.project.is(project) {
            films.looked = looked.collect();
        }
    }

    /// Видела ли служба ветку такой или новее.
    pub(super) fn has_looked_at(
        &self,
        project: ProjectTurn,
        (variant, revision): (VariantId, Revision),
    ) -> bool {
        let films = self.films();
        let seen = films.looked.get(&variant);
        films.project.is(project) && seen.is_some_and(|seen| *seen >= revision)
    }

    /// Как идут плёнки, которые этот клип показывает. Выключенная маска никому не нужна, и ждать её нечего.
    pub(super) fn shown_on_clip(
        &self,
        project: ProjectTurn,
        (variant, clip): (VariantId, ClipId),
    ) -> Vec<FilmState> {
        let films = self.films();
        if !films.project.is(project) {
            return Vec::new();
        }
        let own = films.named.iter();
        let own = own.filter(|own| (own.of.variant, own.of.clip) == (variant, clip));
        let own = own.filter(|own| own.film.is_some());
        own.map(|own| films.state(own)).collect()
    }

    /// Все, что служба знает на этом клипе, вместе с ходом.
    pub(super) fn on_clip(
        &self,
        project: ProjectTurn,
        (variant, clip): (VariantId, ClipId),
    ) -> Vec<(FilmOf, FilmState)> {
        let films = self.films();
        if !films.project.is(project) {
            return Vec::new();
        }
        let own = films.named.iter();
        let own = own.filter(|own| (own.of.variant, own.of.clip) == (variant, clip));
        own.map(|own| (own.of, films.state(own))).collect()
    }

    /// Речь теперь об этом проекте: зовут раньше, чем о нём что-то напишут или прочтут. Опоздавший не меняет ничего.
    pub(super) fn opens(&self, project: ProjectTurn) {
        // Опоздавшему здесь и делать больше нечего.
        let _ = self.films().turns_to(project);
    }

    /// Человек велел: за эту берутся, даже если сразу после щелчка считать не просили, и раньше остальных. Держится это, пока он не остановит её сам: поправил маску — считают и правку.
    /// `project` — где он это велел.
    pub fn ask_for(&self, project: ProjectTurn, of: FilmOf) {
        let mut films = self.films();
        if films.turns_to(project) == Turned::Late {
            return;
        }
        for own in films.of_one_film_with(of) {
            films.stopped.remove(&own);
        }
        films.asked.insert(of);
    }

    /// Человек остановил: сами за неё больше не берутся, пока не попросит снова. У половинок клипа плёнка одна, и останавливают её всем.
    pub fn take_back(&self, project: ProjectTurn, of: FilmOf) {
        let mut films = self.films();
        // Работу прежнего проекта сняли уже при новом: номера там свои, и здесь он ничего не останавливал.
        if films.turns_to(project) == Turned::Late {
            return;
        }
        for own in films.of_one_film_with(of) {
            films.asked.remove(&own);
            films.stopped.insert(own);
        }
    }

    /// Которая это попытка. Другое число — другое дело, и прежний отказ к нему не относится.
    pub(super) fn turn_of(&self, film: Print) -> u64 {
        self.films().turns.get(&film).copied().unwrap_or(0)
    }

    /// Взяться не вышло, и маска в этом не виновата: появится недостающее — попробуют снова.
    pub(super) fn lacks(&self, film: Print, lack: Lack) {
        let mut films = self.films();
        *films.turns.entry(film).or_default() += 1;
        if let Lack::Card(visit) = lack {
            films.card.refuses(visit);
        }
    }

    /// За картой пошли. Откажут — вместе с этим ответом и запомнят: [`Lack::Card`].
    pub(super) fn card_visit(&self) -> CardVisit {
        self.films().card.visit()
    }

    pub(super) fn lacks_card(&self) -> bool {
        self.films().card.is_lacking()
    }

    /// Появилась видеокарта, и за дело снова можно браться.
    pub(super) fn card_is_here(&self) {
        self.films().card.arrives();
    }

    pub(super) fn is_stopped(&self, of: FilmOf) -> bool {
        self.films().stopped.contains(&of)
    }

    pub(super) fn is_asked(&self, of: FilmOf) -> bool {
        self.films().asked.contains(&of)
    }

    /// Что есть в открытых ветках теперь. Чего здесь нет, о том больше не помнят, кроме неудач: клип могли выключить на минуту или отменить правку, а запрет повторять, который держит
    /// служба, остался бы без причины.
    pub(super) fn names(&self, project: ProjectTurn, named: Vec<Named>) {
        let is_told = {
            let mut films = self.films();
            let turned = films.turns_to(project);
            if turned == Turned::Late {
                return;
            }
            let is_same = turned == Turned::Same && films.named == named;
            #[cfg(test)]
            {
                films.rounds += 1;
            }
            let films = &mut *films;
            let known: HashSet<Print> = named.iter().filter_map(|own| own.film).collect();
            let in_work = &films.in_work;
            films.states.retain(|film, own| {
                let has_failed = matches!(own.state, FilmState::Failed(_));
                has_failed || known.contains(film) || in_work.contains(film)
            });
            films.forget_oldest_failures(&known);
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

    /// На показе встретился кадр, который есть на плёнке, но не читается. `clips` — на каких клипах. Которая из их плёнок испорчена, рисовальщик не говорит, поэтому готовыми
    /// их больше не называют, а сверяют все: у целой считать будет нечего, у испорченной заново считают только эти кадры. Не возьмётся за них никто — человек увидит, что маску
    /// снова надо вырезать. Ответ — есть ли что сверять: пока чинят, на тот же кадр натыкаются снова и снова.
    pub fn suspect(
        &self,
        project: ProjectTurn,
        variant: VariantId,
        clips: &HashSet<ClipId>,
    ) -> bool {
        let is_new = {
            let mut films = self.films();
            if !films.project.is(project) {
                return false;
            }
            films.suspect(variant, clips)
        };
        if is_new {
            self.wake();
        }
        is_new
    }

    /// Надо ли сверить её целиком, прежде чем называть готовой.
    pub(super) fn is_suspect(&self, film: Print) -> bool {
        self.films().suspects.contains(&film)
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
            films.card.works();
            if cause == Cause::Asked {
                *films.turns.entry(film).or_default() += 1;
                films.mends.remove(&film);
            }
            let known = films.states.get(&film).map(|known| &known.state);
            // Готовую чаще всего только проверяют: пока считать не начали, она готова.
            if known != Some(&FilmState::Ready) {
                let begun = Known::now(FilmState::Working(0.0));
                films.states.insert(film, begun);
            }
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
    /// Переходит на `project`: номера в другом свои, и прежнее забывают. Переходит тот, кто первым говорит о новом проекте, а не только обход службы: иначе её первый круг
    /// стёр бы неудачу или слово человека, уже сказанные о нём.
    fn turns_to(&mut self, project: ProjectTurn) -> Turned {
        let turned = self.project.turn_to(project);
        // Самая первая просьба могла и кончиться раньше, чем о проекте впервые услышали: она об этом же проекте.
        if turned == Turned::Newer {
            self.named.clear();
            self.looked.clear();
            self.asked.clear();
            self.stopped.clear();
            self.turns.clear();
            self.suspects.clear();
            self.mends.clear();
            let in_work = &self.in_work;
            self.states.retain(|film, _| in_work.contains(film));
        }
        turned
    }

    fn forget_cleared(&mut self, era: u64) {
        if std::mem::replace(&mut self.era, era) == era {
            return;
        }
        let turns = &mut self.turns;
        self.states.retain(|film, own| {
            let stays = own.state != FilmState::Ready || own.era == era;
            if !stays {
                // «Сделано» мог услышать после очистки и тот, кто службу спрашивает: под прежним ключом он за плёнку больше не взялся бы.
                *turns.entry(*film).or_default() += 1;
            }
            stays
        });
    }

    fn suspect(&mut self, variant: VariantId, clips: &HashSet<ClipId>) -> bool {
        let named = self.named.iter().filter(|own| own.of.variant == variant);
        let (seen, others): (Vec<_>, Vec<_>) = named.partition(|own| clips.contains(&own.of.clip));
        let films = |named: Vec<&Named>| -> HashSet<Print> {
            named.into_iter().filter_map(|own| own.film).collect()
        };
        let mut suspects = films(seen);
        if suspects.is_empty() {
            // Рисовальщик зовёт клип иначе: тогда виновата может быть любая.
            suspects = films(others);
        }
        let mut is_new = false;
        for film in suspects {
            let is_ready =
                matches!(self.states.get(&film), Some(own) if own.state == FilmState::Ready);
            if !is_ready || self.suspects.contains(&film) {
                continue;
            }
            is_new = true;
            if self.mends.get(&film).copied().unwrap_or(0) < MENDS_AT_MOST {
                self.suspects.insert(film);
                self.states.remove(&film);
                *self.turns.entry(film).or_default() += 1;
            } else {
                let failure = FilmState::Failed(EngineError::FilmDamaged(PathBuf::new()));
                self.states.insert(film, Known::now(failure));
            }
        }
        is_new
    }

    /// Эта маска и все, у кого с нею одна плёнка.
    fn of_one_film_with(&self, of: FilmOf) -> Vec<FilmOf> {
        let own = self.named.iter().find(|own| own.of == of);
        let film = own.and_then(|own| own.film);
        let others = self.named.iter();
        let others = others.filter(|other| other.of != of && film.is_some() && other.film == film);
        std::iter::once(of)
            .chain(others.map(|own| own.of))
            .collect()
    }

    fn forget_oldest_failures(&mut self, named: &HashSet<Print>) {
        let extra = self.states.len().saturating_sub(FAILURES_KEPT);
        if extra == 0 {
            return;
        }
        let gone = self.states.iter().filter(|(film, own)| {
            matches!(own.state, FilmState::Failed(_)) && !named.contains(film)
        });
        let mut gone: Vec<_> = gone.map(|(film, own)| (own.since, *film)).collect();
        gone.sort_unstable();
        for (_, film) in gone.into_iter().take(extra) {
            self.states.remove(&film);
        }
    }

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

    /// Ролик заменили посреди дела: о плёнке теперь не известно ничего, даже если прежняя была готова. Это не неудача, и возьмутся за неё снова сами.
    pub fn leaves(self) {
        self.known.films().states.remove(&self.film);
    }

    /// Кончили. Готовое — вместе с занятой полкой: пока о нём говорят, его не сотрут.
    pub fn end(self, outcome: Result<&Writing, &EngineError>) {
        let state = match outcome {
            Ok(_) => FilmState::Ready,
            Err(error) => FilmState::Failed(error.clone()),
        };
        let is_ready = state == FilmState::Ready;
        let known = Known {
            era: outcome.map_or(0, Writing::era),
            is_left_to_ask: !is_ready && self.cause == Cause::Asked,
            ..Known::now(state)
        };
        {
            let mut films = self.known.films();
            let has_counted = matches!(
                films.states.insert(self.film, known),
                Some(Known {
                    state: FilmState::Working(_),
                    ..
                })
            );
            if films.suspects.remove(&self.film) && has_counted {
                *films.mends.entry(self.film).or_default() += 1;
            }
        }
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
                if std::thread::panicking() {
                    // Службе это неудача, и второй раз она не возьмётся: без причины маска считалась бы вечно.
                    let failure = EngineError::Neural(NeuralFailure {
                        fault: None,
                        reason: "счёт упал".to_owned(),
                    });
                    films
                        .states
                        .insert(self.film, Known::now(FilmState::Failed(failure)));
                }
            }
        }
        self.known.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{cache_gate::CacheGates, cache_kind::CacheKind};

    const PROJECT: ProjectTurn = ProjectTurn::FIRST;

    fn known(is_seen_early: bool) -> KnownFilms {
        KnownFilms::new(
            Shelf::of(&CacheGates::default(), CacheKind::Cutouts),
            is_seen_early,
        )
    }

    /// Полка, занятая на миг, пока о готовом говорят.
    fn written(known: &KnownFilms) -> Writing {
        known.shelf().write(&|| false).unwrap()
    }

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

    /// Названное для прежнего проекта после названного для нового ничего не меняет: ни запрет человека, ни то, что видно о новом.
    #[test]
    fn a_late_naming_of_the_former_project_changes_nothing() {
        let (former, newer) = crate::session::works::of_project::two_turns();
        let known = known(true);
        known.names(newer, vec![named(1, Some(7), true)]);
        known.take_back(newer, of(1));
        let before = known.state_of(newer, of(1));
        known.names(former, vec![named(2, Some(8), true)]);
        assert!(known.is_stopped(of(1)));
        assert_eq!(known.state_of(newer, of(1)), before);
        assert_eq!(known.state_of(former, of(2)), None);
    }

    /// Человек остановил маску в новом проекте раньше, чем о нём впервые спросили службу: её первый круг этого не стирает. А снятая работа прежнего в новом ничего не останавливает.
    #[test]
    fn a_word_said_before_the_first_round_about_a_new_project_is_kept() {
        let (former, newer) = crate::session::works::of_project::two_turns();
        let known = known(true);
        known.names(former, vec![named(1, Some(7), true)]);
        known.take_back(newer, of(1));
        known.names(newer, vec![named(1, Some(7), true)]);
        known.take_back(former, of(2));
        assert!(known.is_stopped(of(1)) && !known.is_stopped(of(2)));
    }

    /// Готовое стёрли. О том, что дело сделано, тот, кто службу спрашивает, мог услышать уже после очистки, и под прежним именем за него не взялись бы никогда. Поэтому это уже другая
    /// попытка.
    #[test]
    fn a_cleared_film_is_another_attempt() {
        let gates = CacheGates::default();
        let known = KnownFilms::new(Shelf::of(&gates, CacheKind::Cutouts), true);
        known.names(PROJECT, vec![named(1, Some(7), true)]);
        known.begin(7, Cause::Ahead).end(Ok(&written(&known)));
        let before = known.turn_of(7);
        gates.clears(&[CacheKind::Cutouts], || ());
        assert_eq!(known.state_of(PROJECT, of(1)), Some(FilmState::Queued));
        assert_ne!(known.turn_of(7), before);
    }

    /// Просьба кончилась раньше, чем службу впервые спросили о проекте: чем кончилась, помнят и после.
    #[test]
    fn what_ended_before_the_first_question_is_not_forgotten() {
        let known = known(true);
        let failure = EngineError::NothingToTrack;
        known.begin(7, Cause::Asked).end(Err(&failure));
        known.ask_for(PROJECT, of(1));
        known.names(PROJECT, vec![named(1, Some(7), true)]);
        assert_eq!(
            known.state_of(PROJECT, of(1)),
            Some(FilmState::Failed(failure))
        );
        assert!(known.is_left_to_ask(7) && known.is_asked(of(1)));
    }

    /// Две маски одной плёнки идут вместе. Кончилось — помнят, пока её называют; бросили на полпути — она снова ждёт своей очереди.
    #[test]
    fn masks_of_one_film_share_its_progress() {
        let known = known(true);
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
        known.begin(7, Cause::Ahead).end(Ok(&written(&known)));
        assert_eq!(state(1), Some(FilmState::Ready));
        assert_eq!(known.grown(), before + 1);
        known.names(PROJECT, all());
        assert_eq!(state(1), Some(FilmState::Ready), "о готовой помнят");
        let (failure, before_failure) = (EngineError::NothingToTrack, Instant::now());
        known.begin(8, Cause::Ahead).end(Err(&failure));
        assert_eq!(state(3), Some(FilmState::Failed(failure.clone())));
        assert_eq!(known.failure_since(8, before_failure), Some(failure));
        assert_eq!(known.failure_since(8, Instant::now()), None);
        assert_eq!(known.failure_since(7, before_failure), None);
        assert!(!known.is_left_to_ask(8), "сама попробует и снова");
        let asked = known.begin(8, Cause::Asked);
        asked.end(Err(&EngineError::NothingToTrack));
        assert!(known.is_left_to_ask(8));
        drop(known.begin(8, Cause::Asked));
        assert!(!known.is_left_to_ask(8), "новая просьба, новая попытка");
        // Перестали называть — забыли.
        known.names(PROJECT, vec![named(1, Some(9), true)]);
        known.names(PROJECT, all());
        assert_eq!(state(1), Some(FilmState::Queued));
    }

    /// Ждать есть смысл, пока плёнка в очереди или в руках. Остановленную, сорвавшуюся и чужой ветки не ждут.
    #[test]
    fn only_what_somebody_makes_is_worth_waiting_for() {
        let known = known(true);
        let is_coming = || known.is_any_coming(PROJECT, VariantId::MAIN);
        known.names(PROJECT, vec![named(1, Some(7), false)]);
        assert!(!is_coming(), "сами за неё не берутся");
        let own = known.begin(7, Cause::Asked);
        assert!(is_coming(), "в руках, хотя ещё и не началась");
        own.end(Err(&EngineError::NothingToTrack));
        assert!(!is_coming());
        known.names(
            PROJECT,
            vec![named(1, Some(7), true), named(2, Some(8), true)],
        );
        assert!(is_coming(), "вторая в очереди");
        assert!(!known.is_any_coming(PROJECT, VariantId(5)));
        for film in [7, 8] {
            known.begin(film, Cause::Ahead).end(Ok(&written(&known)));
        }
        assert!(!is_coming());
    }

    /// Готовое, которого до конца не видно, картинку раньше времени не дёргает; а просьбу человека помнят, пока маска есть.
    #[test]
    fn what_is_seen_only_whole_does_not_disturb_the_picture() {
        let known = known(false);
        let own = known.begin(1, Cause::Ahead);
        *own.told_at.lock().unwrap() = Instant::now() - TELLS_EVERY;
        own.report(0.5);
        assert_eq!(known.grown(), 0);
        own.end(Ok(&written(&known)));
        assert_eq!(known.grown(), 1);
        known
            .begin(1, Cause::Ahead)
            .end(Err(&EngineError::SurfaceChanges));
        assert_eq!(known.grown(), 1, "и неудача тоже");

        known.names(PROJECT, vec![named(1, None, false), named(2, None, false)]);
        known.ask_for(PROJECT, of(1));
        known.ask_for(PROJECT, of(2));
        known.names(PROJECT, vec![named(1, None, false)]);
        assert!(known.is_asked(of(1)) && !known.is_asked(of(2)));
        known.take_back(PROJECT, of(1));
        assert!(!known.is_asked(of(1)) && known.is_stopped(of(1)));
        known.ask_for(PROJECT, of(1));
        assert!(known.is_asked(of(1)) && !known.is_stopped(of(1)));
    }
    /// Полку очистили — готового на ней нет, и об этом знают сразу. Объявить готовым то, что легло на прежнюю, нельзя.
    #[test]
    fn what_was_cleared_is_no_longer_ready() {
        let gates = CacheGates::default();
        let known = KnownFilms::new(Shelf::of(&gates, CacheKind::Cutouts), true);
        known.names(PROJECT, vec![named(1, Some(7), true)]);
        known.begin(7, Cause::Ahead).end(Ok(&written(&known)));
        assert_eq!(known.state_of(PROJECT, of(1)), Some(FilmState::Ready));
        gates.clears(&[CacheKind::Covers], || ());
        assert_eq!(known.state_of(PROJECT, of(1)), Some(FilmState::Ready));
        gates.clears(&[CacheKind::Cutouts], || {
            assert_eq!(known.state_of(PROJECT, of(1)), Some(FilmState::Queued));
        });
        assert_eq!(known.state_of(PROJECT, of(1)), Some(FilmState::Queued));
    }
}
