//! Просьбы окна к службам. Составляют их в стороне от него.
//!
//! Решают в миг просьбы только мгновенное: чья она и для какой версии документа. Дальше служба разбирает вход и называет, от чего зависит итог, а
//! на большом монтаже это заметная доля секунды. Поэтому окно получает [`Ticket`] сразу и дальше только спрашивает, как дела: отказ приходит той же
//! дорогой, что и неудача самой работы. Прямой дороги к действиям у окна нет, за этим следит правило `service` проверки архитектуры.
//!
//! Знак остановки заводит билет, и работа рождается уже с ним. Поэтому передумать можно в любой миг: ещё не принятая просьба станет работой,
//! которую никто не начнёт.
//!
//! Бывает, что вход просьбы известен только по итогу другой: [`Clerk::ask_with_result_of`]. А бывает, что он меняется, пока работа идёт, и просьбу повторяют:
//! [`Clerk::pursue`]. Ждут за окно и здесь: [`early`].
mod early;
#[cfg(test)]
mod held;
mod lasting;

use super::service::crashed;
use early::{Early, Ripeness, UNTIL_A_RING, WaitingRoom};
use kernel::{Link, PlacedOrder, Placing, Remembered, Session, StopFlag, Waker, reasons};
use lasting::{Asked, Lasting, Verdict};
pub use lasting::{Former, Pursuit};
use protocol::{Action, InputVersions, JobId, JobState, Refusal, RefusalCode, Value};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
    atomic::{AtomicUsize, Ordering},
};

/// Столько просьб разом составляют для одного окна. Не настройка: обычно их одна-две, а каждая держит поток.
const AT_ONCE: usize = 16;

/// На каких условиях берут просьбу.
#[derive(Default)]
struct Terms {
    /// Начнут работу не раньше, чем кончится эта.
    after: Option<Ticket>,
    /// Заменит она только то, что заменила бы первая из повторяемых: [`Placing::only_over`].
    over: Option<Vec<InputVersions>>,
    /// Просьба, которую эта повторяет или продолжает. Её работа уже кончилась, и до тех пор, пока эту не составят, помнить о ней больше некому.
    former: Option<Ticket>,
}

/// Просьба окна: ещё составляется, принята или отклонена. Копия — о той же просьбе.
#[derive(Clone, Debug)]
pub struct Ticket(Arc<Own>);

/// Равны те, что говорят об одной просьбе.
impl PartialEq for Ticket {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug)]
struct Own {
    stop: StopFlag,
    fate: Mutex<Fate>,
    /// Работы заказа, от которых отказались раньше, чем они появились. Берут этот замок только под замком судьбы.
    unwanted: Mutex<Vec<usize>>,
    /// Просьба решилась: будит тех, кто её ждёт.
    decided: Condvar,
    /// Что о ней запомнили, когда приняли. Вместе с этим живёт и то, что служба помнит ради повтора: билет есть — повторить ещё могут.
    remembered: OnceLock<Remembered>,
}

#[derive(Debug)]
enum Fate {
    Underway,
    Taken(PlacedOrder),
    Refused(Refusal),
    /// Передумали или просить стало не о чем раньше, чем её составили.
    GivenUp,
    /// Остаётся в силе: работа у неё уже не первая и, может быть, не последняя.
    Lasting(Lasting),
}

impl Fate {
    /// Просьба кончилась. Та, что остаётся в силе, кончается так, только если нынешняя её работа устарела: у вышедшей или неудавшейся судьба уже есть.
    fn ends(&mut self, end: Self) {
        match (self, end) {
            (Self::Lasting(own), Self::Refused(refusal)) => own.ends(Verdict::Refused(refusal)),
            (Self::Lasting(own), Self::GivenUp) => own.ends(Verdict::GivenUp),
            (fate, end) => *fate = end,
        }
    }
}

/// Как дела у просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Состояние работы, а если их несколько — всех вместе: кончились все — `done`, чем бы ни кончилась каждая.
    pub state: JobState,
    /// `None` — работа одна.
    pub counted: Option<Counted>,
}

/// Сколько работ заказа уже кончилось.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counted {
    pub over: usize,
    pub all: usize,
}

impl From<JobState> for Look {
    fn from(state: JobState) -> Self {
        Self {
            state,
            counted: None,
        }
    }
}

impl Ticket {
    fn of(stop: StopFlag, fate: Fate) -> Self {
        let fate = Mutex::new(fate);
        let decided = Condvar::new();
        Self(Arc::new(Own {
            stop,
            fate,
            unwanted: Mutex::default(),
            decided,
            remembered: OnceLock::new(),
        }))
    }

    /// Просьба, которую и составить не вышло.
    pub fn refused(refusal: Refusal) -> Self {
        Self::of(StopFlag::default(), Fate::Refused(refusal))
    }

    fn fate(&self) -> MutexGuard<'_, Fate> {
        self.0.fate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Нынешняя работа просьбы, которая остаётся в силе.
    fn now(&self) -> Option<Self> {
        match &*self.fate() {
            Fate::Lasting(own) => Some(own.now()),
            _ => None,
        }
    }

    /// Ждёт, пока просьбу составят, и называет её работы. Недолго, но не для окна.
    fn placed(&self) -> Result<PlacedOrder, Refusal> {
        if let Some(now) = self.now() {
            return now.placed();
        }
        let is_underway = |fate: &mut Fate| matches!(fate, Fate::Underway);
        let fate = self.0.decided.wait_while(self.fate(), is_underway);
        match &*fate.unwrap_or_else(PoisonError::into_inner) {
            Fate::Taken(placed) => Ok(*placed),
            Fate::Refused(refusal) => Err(refusal.clone()),
            Fate::GivenUp => Err(dependency_failed(None)),
            Fate::Underway | Fate::Lasting(_) => Err(crashed()),
        }
    }

    /// Номер работы. `None` — его ещё или уже нет. Как она идёт, окно знает по самой просьбе, а номер нужен тому, кто читает её находки: служба помнит их по нему.
    pub fn job(&self) -> Option<JobId> {
        match &*self.fate() {
            Fate::Taken(placed) => placed.job(),
            Fate::Lasting(own) => own.now().job(),
            _ => None,
        }
    }

    /// Стала ли просьба работой. Пока нет, она ни за кем не стоит: место в очереди у неё только появится.
    pub fn is_placed(&self) -> bool {
        match &*self.fate() {
            Fate::Taken(_) => true,
            Fate::Lasting(own) => own.now().is_placed(),
            _ => false,
        }
    }

    /// Просьба, которую ещё составляют, и та, что уже стала работой.
    #[cfg(test)]
    pub fn of_tests(job: Option<JobId>) -> Self {
        Self::of(StopFlag::default(), {
            let placed = job.map(PlacedOrder::Job);
            placed.map_or(Fate::Underway, Fate::Taken)
        })
    }

    /// Как дела. Работу, чей итог ядро уже забыло, готовой или отменённой не зовут: чем она кончилась, неизвестно.
    pub fn look(&self, session: &Session, link: Link) -> Look {
        let placed = match &*self.fate() {
            Fate::Lasting(own) => {
                let verdict = match self.0.stop.is_raised() {
                    true => Verdict::GivenUp,
                    false => own.verdict(),
                };
                let now = own.now();
                return verdict.about(now.look(session, link));
            }
            Fate::GivenUp => return JobState::Cancelled.into(),
            Fate::Underway if self.0.stop.is_raised() => return JobState::Cancelled.into(),
            Fate::Underway => return JobState::Queued { ahead: None }.into(),
            Fate::Refused(refusal) => {
                let refusal = refusal.clone();
                return JobState::Failed { refusal }.into();
            }
            Fate::Taken(placed) => *placed,
        };
        let look = match placed {
            PlacedOrder::Job(job) => session.job(link, job).map(|job| job.state.into()),
            PlacedOrder::Series { first, count } => {
                let look = session.look_at_series(link, first, count);
                look.map(|look| Look {
                    state: look.state,
                    counted: Some(Counted {
                        over: look.over,
                        all: look.all,
                    }),
                })
            }
        };
        look.unwrap_or_else(|refusal| JobState::Failed { refusal }.into())
    }

    /// То же без счёта.
    pub fn state(&self, session: &Session, link: Link) -> JobState {
        self.look(session, link).state
    }

    /// Как дела у работы заказа с этим местом. Отказали всему заказу или его ещё составляют — так дела у каждой.
    pub fn look_at_nth(&self, session: &Session, link: Link, at: usize) -> JobState {
        match self.nth(at) {
            Some(job) => {
                let job = session.job(link, job);
                job.map_or_else(|refusal| JobState::Failed { refusal }, |job| job.state)
            }
            None => self.state(session, link),
        }
    }

    fn nth(&self, at: usize) -> Option<JobId> {
        if let Some(now) = self.now() {
            return now.nth(at);
        }
        let first = match *self.fate() {
            Fate::Taken(PlacedOrder::Series { first, .. }) => first,
            _ => return None,
        };
        Some(JobId(first.0.saturating_add(at as u64)))
    }

    /// Останавливает одну работу заказа, остальные идут дальше. Просьбу ещё составляют — остановят, как только работа появится.
    pub fn give_up_nth(&self, session: &Session, link: Link, at: usize) {
        {
            let fate = self.fate();
            if matches!(*fate, Fate::Underway) {
                self.unwanted().push(at);
                return;
            }
        }
        self.stop_nth(session, link, at);
    }

    fn unwanted(&self) -> MutexGuard<'_, Vec<usize>> {
        self.0
            .unwanted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Работы появились. Те, от которых успели отказаться, останавливают сразу.
    fn stop_unwanted(&self, session: &Session, link: Link) {
        let unwanted = {
            // Под замком судьбы: после неё в этот список уже никто не пишет.
            let _fate = self.fate();
            std::mem::take(&mut *self.unwanted())
        };
        for at in unwanted {
            self.stop_nth(session, link, at);
        }
    }

    fn stop_nth(&self, session: &Session, link: Link, at: usize) {
        if let Some(job) = self.nth(at)
            && let Err(refusal) = session.cancel_job(link, job)
        {
            // Кончилась сама раньше, чем её остановили.
            eprintln!("Работу не остановить: {:?}", refusal.reason);
        }
    }

    /// Больше не нужно, и неважно, успела ли из просьбы выйти работа. Кончилась сама — останавливать нечего.
    pub fn give_up(&self, session: &Session, link: Link) {
        if let Err(refusal) = session.recall_order(link, &self.0.stop) {
            eprintln!("Работу не остановить: {:?}", refusal.reason);
        }
        // Свой знак у такой просьбы — «не повторять», а у её работы он другой.
        if let Some(now) = self.now().filter(|now| !now.state(session, link).is_over()) {
            now.give_up(session, link);
        }
    }
}

/// Составляет просьбы одного клиента. Каждую — в своём потоке: та, что зависла на диске, соседних не держит.
#[derive(Clone)]
pub struct Clerk {
    scribe: Scribe,
    early: Arc<WaitingRoom>,
}

/// От чьего имени составляют и сколько разом.
#[derive(Clone)]
struct Scribe {
    session: Session,
    link: Link,
    /// Окну пора взглянуть: просьба решилась. О самой работе расскажет ядро, а об отказе — только так.
    told: Waker,
    busy: Arc<AtomicUsize>,
    #[cfg(test)]
    held: held::Held,
}

/// Освобождает место, чем бы просьба ни кончилась.
struct Seat(Arc<AtomicUsize>);

impl Drop for Seat {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Просьба в руках у потока, который её составляет. Упал он — просьба кончилась отказом, а не ждёт ответа вечно.
struct InHands {
    ticket: Ticket,
    told: Waker,
    seat: Option<Seat>,
    is_decided: bool,
}

impl InHands {
    fn seated(mut self, seat: Seat) -> Self {
        self.seat = Some(seat);
        self
    }

    fn is_recalled(&self) -> bool {
        self.ticket.0.stop.is_raised()
    }

    /// Не понадобилась. Отказом это не зовут.
    fn give_up(mut self) {
        self.ends(Fate::GivenUp);
    }

    fn end(mut self, answer: Result<PlacedOrder, Refusal>) {
        self.ends(answer.map_or_else(Fate::Refused, Fate::Taken));
    }

    fn ends(&mut self, end: Fate) {
        self.ticket.fate().ends(end);
        self.is_decided = true;
    }
}

impl Drop for InHands {
    fn drop(&mut self) {
        if !self.is_decided {
            self.ticket.fate().ends(Fate::Refused(crashed()));
        }
        self.ticket.0.decided.notify_all();
        // Место свободно раньше, чем об ответе узнают.
        self.seat = None;
        self.told.wake();
    }
}

impl Scribe {
    /// Место для ещё одной просьбы. `None` — составляют столько, сколько можно.
    fn seat(&self) -> Option<Seat> {
        let seat = Seat(Arc::clone(&self.busy));
        (self.busy.fetch_add(1, Ordering::AcqRel) < AT_ONCE).then_some(seat)
    }

    /// Новая просьба. Места она ещё не заняла.
    fn take_up(&self) -> InHands {
        InHands {
            ticket: Ticket::of(StopFlag::default(), Fate::Underway),
            told: self.told.clone(),
            seat: None,
            is_decided: false,
        }
    }

    /// Составляет в стороне. Чем кончилось, скажет билет.
    fn compose(&self, in_hands: InHands, action: Action, terms: Terms) {
        let stop = in_hands.ticket.0.stop.clone();
        let placing = match self.session.begin_order(self.link, action, stop) {
            Ok(placing) => placing,
            Err(refusal) => return in_hands.end(Err(refusal)),
        };
        if let Some(own) = placing.remembered() {
            // Просьба у билета одна, и второй раз сюда с ним не приходят.
            in_hands.ticket.0.remembered.get_or_init(|| own);
        }
        let (session, link) = (self.session.clone(), self.link);
        #[cfg(test)]
        let held = self.held.clone();
        let thread = std::thread::Builder::new().name("works-order".to_owned());
        let thread = thread.spawn(move || {
            #[cfg(test)]
            held.pass();
            let Terms {
                after,
                over,
                former,
            } = terms;
            let first = after.map(|first| first.placed()).transpose();
            let placed = first.and_then(|first| {
                let jobs = first.into_iter().flat_map(PlacedOrder::jobs);
                let placing = jobs.fold(placing, Placing::after);
                match over {
                    Some(first) => placing.only_over(first).place(),
                    None => placing.place(),
                }
            });
            // Служба уже нашла прежнюю просьбу или отказала: дальше её помнит эта.
            drop(former);
            let ticket = in_hands.ticket.clone();
            in_hands.end(placed);
            ticket.stop_unwanted(&session, link);
        });
        if let Err(error) = thread {
            // Просьба осталась в теле потока и вместе с ним уже кончилась отказом.
            eprintln!("Просьбу некому составить: {error}");
        }
    }
}

impl Clerk {
    /// `told` — звонок этого же подключения: [`Session::ear`]. Им же будят того, кто ждёт за ранние просьбы.
    pub fn new(session: Session, link: Link, told: Waker) -> Self {
        let scribe = Scribe {
            session,
            link,
            told,
            busy: Arc::default(),
            #[cfg(test)]
            held: Default::default(),
        };
        Self {
            early: Arc::new(WaitingRoom::new(scribe.clone())),
            scribe,
        }
    }

    /// Просит и не ждёт. Просьба — о том, что в документе сейчас, а составится раньше та, что проще.
    pub fn ask(&self, action: Action) -> Ticket {
        self.ask_then(action, None)
    }

    /// То же, но начнут работу не раньше, чем кончится `first`. Сорвалась та или её остановили — эта кончится отказом сама: следить за ними некому и не надо, окно может быть и
    /// свёрнуто.
    pub fn ask_after(&self, first: &Ticket, action: Action) -> Ticket {
        self.ask_then(action, Some(first.clone()))
    }

    /// То же, когда и вход второй известен только по итогу первой: `next` читает его и составляет просьбу. Ответил `None` — просить не о чем, и вторая кончается отменой, а не отказом.
    ///
    /// Кадров окна и здесь не нужно. «Стоп», другой проект и закрытие отпускают ждущего сразу. Просьб таких бывает сколько угодно: ждёт за них один поток, а составляют в том же
    /// пределе, что и остальные, и без места просьба не отказывает, а ждёт его.
    pub fn ask_with_result_of(
        &self,
        first: &Ticket,
        next: impl FnOnce(&Value) -> Option<Action> + Send + 'static,
    ) -> Ticket {
        let scribe = &self.scribe;
        // Номера в обеих просьбах — этого проекта.
        let project = match scribe.session.view(scribe.link) {
            Ok(view) => view.project,
            Err(refusal) => return Ticket::refused(refusal),
        };
        let in_hands = scribe.take_up();
        let ticket = in_hands.ticket.clone();
        let (former, first, mut next) = (first.clone(), first.clone(), Some(next));
        let when = move |scribe: &Scribe| match first.state(&scribe.session, scribe.link) {
            JobState::Done { result } => {
                let told = result.unwrap_or_default();
                let action = next.take().and_then(|next| next(&told));
                action.map_or(Ripeness::NotNeeded, Ripeness::Ripe)
            }
            // Первую не взяли вовсе: причина у обеих одна.
            JobState::Failed { refusal } if !first.is_placed() => Ripeness::Never(refusal),
            state if state.is_over() => Ripeness::Never(dependency_failed(first.job())),
            _ => Ripeness::NotYet(UNTIL_A_RING),
        };
        let early = Early::new(in_hands, project, Box::new(when));
        self.early.take(early.following(former));
        ticket
    }

    /// Зовёт `act`, когда просьба кончится: окно к тому мигу может быть и свёрнуто. Зовут в потоке ожидания, за ним стоят и остальные: ни диска, ни долгого счёта здесь быть не
    /// должно. Открыли другой проект — не зовут: то, о чём просили, кончилось вместе с прежним.
    pub fn when_over(&self, ticket: &Ticket, act: impl FnOnce(&JobState) + Send + 'static) {
        let scribe = &self.scribe;
        // Сессия закрывается: звать уже некому и незачем.
        let Ok(view) = scribe.session.view(scribe.link) else {
            return;
        };
        let (ticket, mut act) = (ticket.clone(), Some(act));
        let when = move |scribe: &Scribe| {
            let state = ticket.state(&scribe.session, scribe.link);
            if !state.is_over() {
                return Ripeness::NotYet(UNTIL_A_RING);
            }
            if let Some(act) = act.take() {
                act(&state);
            }
            Ripeness::NotNeeded
        };
        self.early
            .take(Early::new(scribe.take_up(), view.project, Box::new(when)));
    }

    /// Просит о деле, а не об одной работе: устарела она — просят снова, уже о нынешнем монтаже той же ветки. Кадров окна для этого не нужно. Кто просит так, `outdated` не увидит.
    pub fn pursue(&self, action: Action, pursuit: Pursuit) -> Ticket {
        let now = self.ask(action.clone());
        self.stand_on((Arc::new(action.into()), now), pursuit)
    }

    /// То же, когда вход известен только по итогу `first`: [`Self::ask_with_result_of`].
    pub fn pursue_with_result_of(
        &self,
        first: &Ticket,
        next: impl FnOnce(&Value) -> Option<Action> + Send + 'static,
        pursuit: Pursuit,
    ) -> Ticket {
        let asked = Asked::default();
        let known = Arc::clone(&asked);
        let now = self.ask_with_result_of(first, move |told| {
            let action = next(told)?;
            Some(known.get_or_init(|| action).clone())
        });
        self.stand_on((asked, now), pursuit)
    }

    /// Дальше за просьбой смотрит тот, кто её повторит.
    fn stand_on(&self, (asked, now): (Asked, Ticket), pursuit: Pursuit) -> Ticket {
        match lasting::begin(&self.scribe, (asked, now.clone()), pursuit) {
            Ok((ticket, early)) => {
                self.early.take(early);
                ticket
            }
            // Такой ветки нет, или окно уже закрывается: о том же скажет и сама просьба.
            Err(_) => now,
        }
    }

    fn ask_then(&self, action: Action, first: Option<Ticket>) -> Ticket {
        let Some(seat) = self.scribe.seat() else {
            let busy = Refusal::new(RefusalCode::Busy).because(reasons::TOO_MANY_ORDERS);
            return Ticket::refused(busy);
        };
        let in_hands = self.scribe.take_up().seated(seat);
        let ticket = in_hands.ticket.clone();
        let terms = Terms {
            after: first,
            ..Terms::default()
        };
        self.scribe.compose(in_hands, action, terms);
        ticket
    }

    /// Просьбы составлять не начинают, пока их не отпустят.
    #[cfg(test)]
    pub fn holds(&self, is_held: bool) {
        self.scribe.held.holds(is_held);
    }

    /// Сколько раз заводили поток, который ждёт за ранние просьбы, и есть ли он сейчас.
    #[cfg(test)]
    pub fn waiting_threads(&self) -> (usize, bool) {
        self.early.threads()
    }
}

/// Та, которую ждали, итога не дала.
fn dependency_failed(job: Option<JobId>) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::JOB_DEPENDENCY_FAILED);
    match job {
        Some(job) => refusal.with("job", job.0),
        None => refusal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// Поток упал, составляя просьбу. Она кончилась отказом, место освободилось, и окно об этом разбудили.
    #[test]
    fn a_crashed_order_does_not_wait_for_ever() {
        let busy = Arc::new(AtomicUsize::new(1));
        let host = crate::session::open(
            crate::session::works::fake::spoken_film().0,
            &crate::session::ClientSettings::default(),
            Default::default(),
        );
        let host = host.unwrap();
        let mut ear = host.ear_for_overseers();
        let ticket = Ticket::of_tests(None);
        let in_hands = InHands {
            ticket: ticket.clone(),
            told: ear.waker(),
            seat: Some(Seat(Arc::clone(&busy))),
            is_decided: false,
        };
        let falling = AssertUnwindSafe(move || {
            let _in_hands = in_hands;
            panic!("так падает поток");
        });
        assert!(catch_unwind(falling).is_err());
        let Fate::Refused(refusal) = &*ticket.fate() else {
            panic!("просьба так и ждёт");
        };
        assert_eq!(refusal.reason.as_deref(), Some(reasons::CRASHED));
        assert_eq!(busy.load(Ordering::Acquire), 0);
        assert!(ear.has_news());
    }
}
