//! Что служба помнит о стабилизации: какие движения измерены, чем кончилась каждая просьба, каких краёв не хватает и о чём просит то, что сейчас под рукой.
//!
//! Самих путей здесь нет: их знает документ. Окно спрашивает эту память в каждом кадре, и ни диска, ни замка ядра за ней нет.
use super::super::{
    card::{Card, CardVisit},
    replaced::Replaced,
};
use crate::session::works::of_project::{OfProject, Turned};
use crate::{
    engine::{
        cache_gate::CacheGates,
        cache_kind::CacheKind,
        steady_making::{PrintedAsk, SteadyAsk, path_in, picture_of},
    },
    model::{
        knowledge::{Knowledge, Told},
        project::Project,
        steadiness::{SteadyPicture, SteadyQuestion},
    },
};
use kernel::{ProjectTurn, Waker};
use media_engine::{
    error::EngineError,
    steady::{EdgePart, Steadied, Studied},
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// Чаще этого о ходе не рассказывают. Не настройка: доля на глаз и так растёт плавно, а каждый рассказ — кадр окна.
const TELLS_EVERY: Duration = Duration::from_millis(100);

/// Отпечаток просьбы или движения: два одинаковых — одна и та же работа.
pub(super) type Print = u64;

/// Память. Копия — та же самая.
#[derive(Clone)]
pub struct KnownSteady(Arc<Memory>);

struct Memory {
    state: Mutex<State>,
    /// Полки замеров и краёв: их очищают, и посчитанное по ним надо считать заново.
    gates: CacheGates,
    replaced: Replaced,
    /// Кого будить. Окно у программы одно.
    window: OnceLock<Waker>,
}

/// Дело, которое сейчас считают.
#[derive(Clone, Copy)]
struct InWork {
    /// Для какого проекта: `None` — проект работе ни при чём.
    project: Option<ProjectTurn>,
    print: Print,
    share: f32,
}

#[derive(Default)]
struct State {
    project: OfProject,
    /// Просьбы того, что человек прямо сейчас ведёт рукой. В документе их ещё нет, а показать ответ надо сразу.
    in_hand: Arc<[SteadyAsk]>,
    /// О чём просят открытые ветки и рука, по порядку.
    asked: Vec<Named>,
    /// Измеренные движения. Неудача — тоже итог: по ней отвечают всем, кто этого движения ждал.
    motions: HashMap<Print, Known<Option<EngineError>>>,
    answers: HashMap<Print, Known<Answer>>,
    /// Что делают сейчас и какая часть позади.
    work: Option<InWork>,
    /// Сколько кусков краёв легло на диск. Лёг кусок, пока придумывали путь, — путь мог его и не застать.
    arrived: u64,
    /// Есть ли на чём считать: нет — сами не берутся.
    card: Card,
}

/// Одно дело и все, кто о нём спрашивает. Вопросов бывает несколько: сила у штатива ничего не меняет, и две ветки с разной силой ждут одного и того же.
#[derive(Clone, Debug)]
pub(super) struct Named {
    pub ask: PrintedAsk,
    pub print: Print,
    pub motion: Option<Print>,
    pub questions: Vec<SteadyQuestion>,
}

/// О каких краях просят.
#[derive(Debug, Default, PartialEq)]
pub struct AskedEdges {
    pub parts: Vec<EdgePart>,
    /// У скольких просьб пути ещё нет.
    pub undecided: usize,
}

/// Чем кончилось: готовый путь или почему его нет.
pub(super) type Outcome = Result<Arc<Steadied>, EngineError>;

/// Узнанное вместе с тем, какими были полки, когда за дело взялись.
struct Known<T> {
    era: u64,
    outcome: T,
}

struct Answer {
    /// Что ответили. По этому узнают, до кого ответ ещё не дошёл.
    outcome: Outcome,
    /// Каких кусков краёв не было. Пришли все — путь приблизил бы картинку меньше, и его считают снова.
    lacks: Vec<EdgePart>,
    /// Который это раз: края приходят и после новой попытки.
    turn: u64,
    is_outdated: bool,
}

/// О чём не успели сказать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lost {
    /// Как движется камера в ролике.
    Motion(Print),
    /// Каким путём её вести.
    Answer(Print),
}

/// Как идёт одна просьба.
#[derive(Clone, Debug, PartialEq)]
pub enum SteadyState {
    /// Возьмутся сами, но очередь ещё не дошла.
    Queued,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready(Arc<Steadied>),
    /// Клип показывают, как он снят.
    Failed(EngineError),
}

impl KnownSteady {
    pub(in crate::session::services::objects) fn beside(gates: &CacheGates) -> Self {
        Self(Arc::new(Memory {
            state: Mutex::default(),
            gates: gates.clone(),
            replaced: Replaced::default(),
            window: OnceLock::new(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Под замком только запоминают: паника соседа памяти не портит.
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Другое число — полку замеров или краёв с тех пор очищали.
    pub(super) fn era(&self) -> u64 {
        let shelves = [CacheKind::CameraMotion, CacheKind::Edges];
        shelves.map(|kind| self.0.gates.era(kind)).iter().sum()
    }

    /// Ролики, которые заменили посреди замера.
    pub(super) fn replaced(&self) -> &Replaced {
        &self.0.replaced
    }

    /// Полки, на которых лежит то, что здесь помнят.
    pub(super) fn gates(&self) -> &CacheGates {
        &self.0.gates
    }

    /// Кому рассказывать о ходе.
    pub fn tells(&self, window: Waker) {
        // Второе окно той же программы не бывает: первое и остаётся.
        let _ = self.0.window.set(window);
    }

    fn wake(&self) {
        if let Some(window) = self.0.window.get() {
            window.wake();
        }
    }

    /// Открыт этот проект: сделанное и не вышедшее в прежнем о нём не говорит. Назад счёт не идёт.
    pub(in crate::session::services::objects) fn opens(&self, project: ProjectTurn) {
        let mut state = self.state();
        // Опоздавшему здесь и делать больше нечего.
        let _ = state.turns_to(project);
    }

    /// Окно рассказывает, о чём просит документ под рукой. Пусто — рука свободна, и всё нужное видно в самом документе. Ответ — изменилось ли что-нибудь: тогда служб пора
    /// спросить снова.
    pub fn holds(&self, project: ProjectTurn, asks: Vec<SteadyAsk>) -> bool {
        let mut state = self.state();
        if !state.turns_to(project) {
            return false;
        }
        if *state.in_hand == *asks {
            return false;
        }
        state.in_hand = asks.into();
        true
    }

    pub(super) fn in_hand(&self, project: ProjectTurn) -> Arc<[SteadyAsk]> {
        let state = self.state();
        if state.project.is(project) {
            Arc::clone(&state.in_hand)
        } else {
            Arc::default()
        }
    }

    /// О чём просят теперь. Об остальном больше не помнят.
    pub(super) fn names(&self, project: ProjectTurn, named: Vec<Named>) {
        let mut state = self.state();
        if !state.turns_to(project) {
            return;
        }
        let motions: HashSet<Print> = named.iter().filter_map(|own| own.motion).collect();
        state.motions.retain(|motion, _| motions.contains(motion));
        let prints: HashSet<Print> = named.iter().map(|own| own.print).collect();
        state.answers.retain(|print, _| prints.contains(print));
        state.asked = named;
    }

    /// Все, кто спрашивает об этом прямо сейчас.
    pub(super) fn askers_of(&self, print: Print) -> Vec<SteadyQuestion> {
        let state = self.state();
        let own = state.asked.iter().filter(|own| own.print == print);
        own.flat_map(|own| own.questions.clone()).collect()
    }

    /// Измерено ли это движение. Неудача — тоже итог.
    pub(super) fn is_measured(&self, motion: Print) -> bool {
        let era = self.era();
        let state = self.state();
        let known = state.motions.get(&motion);
        known.is_some_and(|known| known.era == era)
    }

    /// Почему движение измерить не вышло.
    pub(super) fn why_not_measured(&self, motion: Print) -> Option<EngineError> {
        self.state().motions.get(&motion)?.outcome.clone()
    }

    /// Ответ, которому можно верить. `None` — его ещё нет, пришли края, которых не хватало, или полку с тех пор очистили.
    pub(super) fn fresh(&self, ask: Print) -> Option<Outcome> {
        let era = self.era();
        let state = self.state();
        let known = state.answers.get(&ask)?;
        let is_fresh = known.era == era && !known.outcome.is_outdated;
        is_fresh.then(|| known.outcome.outcome.clone())
    }

    /// Который раз на неё отвечают: у новой попытки и дело новое.
    pub(super) fn turn_of(&self, ask: Print) -> u64 {
        let state = self.state();
        let known = state.answers.get(&ask);
        known.map_or(0, |known| known.outcome.turn)
    }

    /// За картой пошли. Откажут — вместе с этим ответом и запомнят.
    pub(super) fn card_visit(&self) -> CardVisit {
        self.state().card.visit()
    }

    pub(super) fn has_no_card(&self, visit: CardVisit) {
        self.state().card.refuses(visit);
    }

    pub(super) fn lacks_card(&self) -> bool {
        self.state().card.is_lacking()
    }

    /// Сколько раз не нашлось карты: у новой попытки и дело новое.
    pub(super) fn card_refusals(&self) -> u64 {
        self.state().card.refusals()
    }

    /// Появилась видеокарта, и за дело снова можно браться.
    pub fn card_is_here(&self) {
        self.state().card.arrives();
    }

    /// Работа взялась за это для такого проекта.
    pub(super) fn begin(&self, project: Option<ProjectTurn>, print: Print) -> OwnStudy {
        let arrived = {
            let mut state = self.state();
            state.card.works();
            state.work = Some(InWork {
                project,
                print,
                share: 0.0,
            });
            state.arrived
        };
        self.wake();
        OwnStudy {
            project,
            print,
            arrived,
            era: self.era(),
            told_at: Instant::now(),
            known: self.clone(),
        }
    }

    /// За такое дело сами больше не возьмутся, а сказать, чем оно кончилось, оно не успело: упало или зависло. Клип ждал бы его вечно, поэтому ответ есть и здесь: не вышло. Ответили
    /// тем временем по просьбе — верят тому.
    pub(super) fn is_given_up(&self, lost: Lost, why: EngineError) {
        let era = self.era();
        match lost {
            Lost::Motion(motion) if !self.is_measured(motion) => {
                let known = Known {
                    era,
                    outcome: Some(why),
                };
                self.state().motions.insert(motion, known);
            }
            Lost::Answer(ask) if self.fresh(ask).is_none() => {
                let turn = self.turn_of(ask);
                let outcome = Answer {
                    outcome: Err(why),
                    lacks: Vec::new(),
                    turn,
                    is_outdated: false,
                };
                self.state().answers.insert(ask, Known { era, outcome });
            }
            Lost::Motion(_) | Lost::Answer(_) => {}
        }
    }

    /// Ответы документа вместе с теми, которые служба узнала позже. Так работа, которая взяла монтаж до ответа, дожидается его сама.
    pub fn learned(&self, document: &Project, knowledge: &Knowledge) -> Knowledge {
        let asks = SteadyAsk::all_of(document);
        if asks.is_empty() {
            return knowledge.clone();
        }
        let own = knowledge.steady_pictures();
        let told = asks.into_iter().map(PrintedAsk::from).map(|ask| {
            let fresh = match own.settled(ask.question()) {
                Some(_) => None,
                None => self.fresh(ask.print()),
            };
            let told = match fresh {
                // Не вышло — тоже ответ: клип показывают, как он снят.
                Some(outcome) => Told::Exact(outcome.ok().map(picture_of)),
                None => own.told(ask.question()),
            };
            (ask.question().clone(), told)
        });
        knowledge.with_steady_pictures(told.collect())
    }

    /// Сколько готово у первого пути камеры, которого документ ещё ждёт. `None` — ответили на все просьбы.
    pub fn coming(&self, document: &Project, knowledge: &Knowledge) -> Option<f32> {
        let asks = SteadyAsk::all_of(document).into_iter();
        let waiting = asks.map(PrintedAsk::from).filter_map(|ask| {
            if self.fresh(ask.print()).is_some() {
                return None;
            }
            match self.state_of(&ask, knowledge) {
                SteadyState::Queued => Some(0.0),
                SteadyState::Working(share) => Some(share),
                SteadyState::Ready(_) | SteadyState::Failed(_) => None,
            }
        });
        // Тот, что уже считают, раньше ждущих: его доля растёт.
        waiting.reduce(f32::max)
    }

    /// Как идёт эта просьба. Ответы на них лежат в самом документе, а сюда смотрят за ходом и за причиной отказа.
    pub fn state_of(&self, ask: &PrintedAsk, knowledge: &Knowledge) -> SteadyState {
        let state = self.state();
        let Some(answer) = knowledge.steady_pictures().settled(ask.question()) else {
            let is_own = |work: Print| work == ask.print() || Some(work) == ask.motion();
            // Дело прежнего проекта идёт, пока его поток не заметил отмену: о нынешнем оно не говорит.
            let own = state.work.filter(|work| {
                let is_of_now = work.project.is_none() || work.project == state.project.get();
                is_of_now && is_own(work.print)
            });
            return own.map_or(SteadyState::Queued, |work| SteadyState::Working(work.share));
        };
        if let Some(path) = answer.and_then(path_in) {
            return SteadyState::Ready(Arc::clone(path));
        }
        let known = state.answers.get(&ask.print());
        let failure = known.and_then(|known| known.outcome.outcome.clone().err());
        SteadyState::Failed(failure.unwrap_or(EngineError::NothingToTrack))
    }

    /// Куски краёв, без которых картинку приходится приближать сильнее, в том порядке, в каком о них просят.
    pub fn lacking_edges(&self) -> Vec<EdgePart> {
        let state = self.state();
        let asked = state.asked.iter();
        let answers = asked.filter_map(|own| state.answers.get(&own.print));
        let mut lacking: Vec<EdgePart> = Vec::new();
        for part in answers.flat_map(|known| &known.outcome.lacks) {
            if !lacking.contains(part) {
                lacking.push(part.clone());
            }
        }
        lacking
    }

    /// Все края, о которых просят, готовы они или нет. Просят о них, только когда путь уже есть: пока его ищут, неизвестно и то, чего ему не хватает.
    pub fn edges(&self) -> AskedEdges {
        let era = self.era();
        let state = self.state();
        let mut asked = AskedEdges::default();
        for own in &state.asked {
            let Some(filmed) = &own.ask.need().fill else {
                continue;
            };
            let answer = state.answers.get(&own.print);
            match answer.filter(|known| known.era == era) {
                None => asked.undecided += 1,
                // Убрать тряску не вышло, и края ни к чему.
                Some(known) if known.outcome.outcome.is_err() => {}
                Some(_) => {
                    for part in EdgePart::covering(filmed) {
                        if !asked.parts.contains(&part) {
                            asked.parts.push(part);
                        }
                    }
                }
            }
        }
        asked
    }

    /// Кусок лёг на диск. Ответ — пришло ли для какой-нибудь просьбы всё, чего ей не хватало: тогда служб пора спросить снова.
    pub fn edges_arrived(&self, part: &EdgePart) -> bool {
        let mut state = self.state();
        state.arrived += 1;
        let mut is_complete = false;
        for known in state.answers.values_mut() {
            let lacks = &mut known.outcome.lacks;
            let had = lacks.len();
            lacks.retain(|lacking| lacking != part);
            if had > 0 && lacks.is_empty() {
                known.outcome.outdate();
                is_complete = true;
            }
        }
        is_complete
    }

    /// Последнее ли это слово. Окну хватает ответа в документе, а проверке надо знать, что его тут же не пересмотрят.
    #[cfg(test)]
    pub fn has_settled(&self, ask: &PrintedAsk) -> bool {
        self.fresh(ask.print()).is_some()
    }

    /// Отвечать заново на всё: кеш очистили.
    #[cfg(test)]
    pub fn begins_anew(&self) {
        self.0.gates.clears(&[CacheKind::Edges], || ());
    }
}

impl State {
    /// Переходит на `project`: в другом номера свои, и прежнее к ним не относится. `false` — спрашивающий опоздал, и не изменилось ничего.
    #[must_use = "опоздавшему память менять нельзя"]
    fn turns_to(&mut self, project: ProjectTurn) -> bool {
        match self.project.turn_to(project) {
            Turned::Same => {}
            Turned::Late => return false,
            Turned::First | Turned::Newer => {
                self.in_hand = Arc::default();
                self.asked.clear();
                self.motions.clear();
                self.answers.clear();
            }
        }
        true
    }
}

/// Дошёл ли этот ответ до документа, который знает `told`: внешнее `None` — окончательного ответа у него нет вовсе, внутреннее — убрать тряску не вышло.
pub(super) fn is_told(outcome: &Outcome, told: Option<Option<&SteadyPicture>>) -> bool {
    match (outcome, told) {
        (Ok(own), Some(Some(picture))) => {
            path_in(picture).is_some_and(|told| Arc::ptr_eq(own, told))
        }
        (Err(_), Some(None)) => true,
        _ => false,
    }
}

impl Answer {
    fn outdate(&mut self) {
        self.is_outdated = true;
        self.turn += 1;
    }
}

/// Дело в руках одной работы. Отпустили, не сказав, чем кончилось, — о нём забывают: возьмутся снова.
pub(super) struct OwnStudy {
    project: Option<ProjectTurn>,
    print: Print,
    /// Сколько кусков краёв лежало, когда за дело взялись.
    arrived: u64,
    /// Какими были полки, когда за дело взялись: очистили их посреди него — узнанному верить нельзя.
    era: u64,
    told_at: Instant,
    known: KnownSteady,
}

impl OwnStudy {
    /// Позади такая доля.
    pub fn report(&mut self, share: f32) {
        self.known.state().work = Some(InWork {
            project: self.project,
            print: self.print,
            share,
        });
        if self.told_at.elapsed() >= TELLS_EVERY {
            self.told_at = Instant::now();
            self.known.wake();
        }
    }

    /// Движение измерено или мерить его бесполезно.
    pub fn measured(&self, motion: Print, failure: Option<EngineError>) {
        let known = Known {
            era: self.era,
            outcome: failure,
        };
        self.known.state().motions.insert(motion, known);
    }

    /// На просьбу ответили, и сейчас об этом узнает документ.
    pub fn answered(&self, ask: Print, outcome: Result<Studied, EngineError>) {
        let (outcome, lacks) = match outcome {
            Ok(Studied { steadied, lacks }) => (Ok(steadied), lacks),
            Err(error) => (Err(error), Vec::new()),
        };
        let mut state = self.known.state();
        let former = state.answers.get(&ask);
        let mut turn = former.map_or(0, |known| known.outcome.turn);
        let is_outdated = !lacks.is_empty() && state.arrived != self.arrived;
        turn += u64::from(is_outdated);
        let answer = Answer {
            outcome,
            lacks,
            turn,
            is_outdated,
        };
        let known = Known {
            era: self.era,
            outcome: answer,
        };
        state.answers.insert(ask, known);
    }
}

impl Drop for OwnStudy {
    fn drop(&mut self) {
        {
            let mut state = self.known.state();
            // Зависшую руку ряд заменяет новой, и чужого дела отставшая не трогает.
            let is_own = |work: InWork| work.print == self.print && work.project == self.project;
            if state.work.is_some_and(is_own) {
                state.work = None;
            }
        }
        self.known.wake();
    }
}
