//! Просьба и ответ на неё, даже если связь по дороге оборвалась.
use super::{
    Basis, Link, News, Shared, Subscription,
    state::{Asked, Decided, Phase},
};
use crate::{Error, line::NotSent};
use protocol::{
    Action, ClientId, ClientMessage, Edit, EventNumber, GestureStep, Job, JobId, OperationId,
    QuestionId, Refusal, RefusalCode, Request, RequestId, ServerMessage, SessionId, Subscribe,
    Topic,
};
use std::{
    sync::MutexGuard,
    sync::PoisonError,
    time::{Duration, Instant},
};

/// Чьими глазами ядро видит просьбу: ключи повтора действуют только у одного клиента одного ядра.
#[derive(Clone, PartialEq, Eq)]
struct Asker {
    session: SessionId,
    client: ClientId,
    /// Сколько ядро помнит ответ на ключ.
    remembers_for: Duration,
}

/// Кем и когда просьбу послали впервые. Для другого клиента, другого запуска ядра или позже срока её ключ — новый, и повтор
/// исполнил бы её второй раз.
pub(crate) struct Sent {
    by: Asker,
    at: Instant,
    /// Была посылка, на которую так и не ответили: исполнена она или нет, неизвестно.
    is_in_doubt: bool,
    /// Запуск ядра, по чьей связи пришёл ответ: номера в ответе — его.
    answered_by: Option<SessionId>,
}

impl Sent {
    fn by(asker: Asker) -> Self {
        Self {
            by: asker,
            at: Instant::now(),
            is_in_doubt: false,
            answered_by: None,
        }
    }

    fn is_remembered_by(&self, asker: &Asker) -> bool {
        self.by == *asker && self.at.elapsed() < asker.remembers_for
    }

    pub const fn is_in_doubt(&self) -> bool {
        self.is_in_doubt
    }

    /// `None` — ответа так и не было.
    pub fn answered_by(self) -> Option<SessionId> {
        self.answered_by
    }
}

impl Link {
    /// Просит и ждёт ответа. Оборвалась связь — просит ещё раз: ключ у просьбы прежний, и второй раз её не исполнят. `sent` —
    /// кем её посылали раньше: ту же просьбу повторяют и другим вызовом.
    pub(crate) fn ask(
        &self,
        message: &mut ClientMessage,
        sent: &mut Option<Sent>,
        basis: &Basis,
    ) -> Result<ServerMessage, Error> {
        let shared = &self.shared;
        let until = Instant::now() + shared.settings.answer_within;
        loop {
            let (turn, asker) = shared.wait_for_line(until)?;
            // На каждую прежнюю посылку ответили отказом — значит, эта первая: повторять ещё нечего.
            match sent {
                Some(former) if former.is_in_doubt => {
                    may_repeat(message, former.is_remembered_by(&asker))?;
                }
                _ => *sent = None,
            }
            // Связь и запуск ядра за ней взяты одним взглядом: в другой запуск это дело уже не уйдёт, что бы ни увидели тем
            // временем соседние потоки.
            if !basis.is_good_for(&asker.session) && !claim_nothing_seen(message) {
                // Чисел нового проекта отказ не называет: взять их, не посмотрев, значило бы обойти саму проверку.
                let refusal = Refusal::new(RefusalCode::Conflict).because(PROJECT_REPLACED);
                return Err(refusal.with("read", READ_TO_CONTINUE).into());
            }
            let kernel = asker.session.clone();
            let sent = sent.get_or_insert_with(|| Sent::by(asker));
            let was_in_doubt = std::mem::replace(&mut sent.is_in_doubt, true);
            if let Some(answer) = shared.ask_on(turn, message, until)? {
                sent.is_in_doubt = was_in_doubt;
                sent.answered_by = Some(kernel);
                return Ok(answer);
            }
        }
    }

    /// Шлёт, не дожидаясь ответа: отпустить аренду, снять жест. Не ушло — значит, связи нет, и вместе с ней нет ни того, ни
    /// другого.
    pub fn tell(&self, request: Request) {
        let (turn, id) = {
            let mut state = self.shared.state();
            (state.turn, state.next_request())
        };
        let request = Box::new(request);
        let _ = self
            .shared
            .send(turn, &ClientMessage::Request { id, request });
    }

    pub fn subscribe(
        &self,
        topics: &[Topic],
        after: Option<EventNumber>,
    ) -> Result<Subscription, Error> {
        self.resubscribe(|shared| shared.state().listening.set_wanted(topics, after))
    }

    /// Следит за этой темой и сам, без просьбы программы.
    fn listen_too(&self, topic: Topic) -> Result<(), Error> {
        let is_new = self.shared.state().listening.listen_too(topic);
        if is_new {
            self.resubscribe(|_| {})?;
        }
        Ok(())
    }

    fn resubscribe(&self, change: impl FnOnce(&Shared)) -> Result<Subscription, Error> {
        let shared = &self.shared;
        let turn_to_change = shared.turn_to_subscribe();
        change(shared);
        let until = Instant::now() + shared.settings.answer_within;
        loop {
            let (turn, ..) = shared.wait_for_line(until)?;
            // Связь оборвалась — подпишет уже тот, кто её возвращает, но ответ нужен и здесь.
            if let Some(begun) = shared.send_subscription(turn, &turn_to_change)? {
                return Ok(begun);
            }
        }
    }

    /// Ждёт новости. `None` — за это время ничего не случилось.
    pub fn next_news(&self, within: Duration) -> Result<Option<News>, Error> {
        let until = Instant::now() + within;
        let mut news = None;
        let state = self.shared.state();
        let mut state = self.shared.wait_while(state, until, |state| {
            news = state.news.pop();
            news.is_none() && !matches!(state.phase, Phase::Over(_))
        });
        // Прочитавшая разрыв о смене проекта знает о ней.
        if let Some(News::Gap(gap)) = &news
            && let Some(project) = &gap.project
        {
            // Открытое после смены могли уже записать копией.
            let project = gap.renamed.as_ref().unwrap_or(project);
            let knowledge = &mut state.listening.knowledge;
            knowledge.program_read(gap.resume_after, project.clone());
        }
        match (news, &state.phase) {
            (Some(news), _) => Ok(Some(news)),
            (None, Phase::Over(over)) => Err(over.error()),
            (None, _) => Ok(None),
        }
    }

    /// Ждёт, что решит владелец.
    pub fn wait_for_owner(&self, question: QuestionId, within: Duration) -> Result<Decided, Error> {
        let until = Instant::now() + within;
        let mut decided = None;
        let state = self.shared.state();
        let state = self.shared.wait_while(state, until, |state| {
            decided = state.decision(question);
            decided.is_none() && !matches!(state.phase, Phase::Over(_))
        });
        match (decided, &state.phase) {
            (Some(decided), _) => Ok(decided),
            (None, Phase::Over(over)) => Err(over.error()),
            (None, _) => Ok(Decided::Unanswered),
        }
    }

    /// Пережидает, но не дольше жизни связи.
    pub fn pause(&self, how_long: Duration) -> Result<(), Error> {
        let until = Instant::now() + how_long;
        let state = self.shared.state();
        let state = self
            .shared
            .wait_while(state, until, |state| !matches!(state.phase, Phase::Over(_)));
        match &state.phase {
            Phase::Over(over) => Err(over.error()),
            _ => Ok(()),
        }
    }

    /// Начинает следить за работой. Отдаёт номер последнего известия о ней: ждать надо следующего.
    pub fn watch_job(&self, job: JobId) -> Result<u64, Error> {
        let heard = {
            let mut state = self.shared.state();
            let watched = state.jobs.entry(job).or_default();
            watched.watchers += 1;
            watched.words
        };
        let listens = self.listen_too(Topic::Jobs);
        if listens.is_err() {
            self.forget_job(job);
        }
        listens.map(|()| heard)
    }

    /// Больше не следит. О работе забывают, когда не следит никто.
    pub fn forget_job(&self, job: JobId) {
        let mut state = self.shared.state();
        if let Some(watched) = state.jobs.get_mut(&job) {
            watched.watchers -= 1;
            if watched.watchers == 0 {
                state.jobs.remove(&job);
            }
        }
    }

    /// Сколько раз события рвались: услышанное до разрыва надо перечитать.
    pub fn gaps(&self) -> u64 {
        self.shared.state().gaps
    }

    /// Ждёт известия о работе новее, чем `heard`, и передвигает его. `None` — о ней надо спросить заново: события рвались
    /// или вестей нет дольше, чем ждут ответа. Потерянную весть иначе ждали бы вечно.
    pub fn next_word_of(
        &self,
        job: JobId,
        gaps: u64,
        heard: &mut u64,
    ) -> Result<Option<Job>, Error> {
        loop {
            let until = Instant::now() + self.settings().answer_within;
            let mut word = None;
            let state = self.shared.state();
            let state = self.shared.wait_while(state, until, |state| {
                let watched = state.jobs.get(&job);
                word = watched
                    .filter(|watched| watched.words > *heard)
                    .and_then(|watched| Some((watched.words, watched.last.clone()?)));
                word.is_none() && state.gaps == gaps && !matches!(state.phase, Phase::Over(_))
            });
            match (word, &state.phase) {
                (Some((number, word)), _) => {
                    *heard = number;
                    return Ok(Some(word));
                }
                (None, Phase::Over(over)) => return Err(over.error()),
                (None, _) if state.gaps != gaps => return Ok(None),
                // Работа идёт сколько идёт: спрашивают о ней снова и снова, пока не кончится.
                (None, Phase::Here) => return Ok(None),
                // Спросить не по чему: связь возвращают.
                (None, Phase::Arriving | Phase::Away) => {}
            }
        }
    }
}

impl Shared {
    /// Номер связи и чьими глазами по ней смотрит ядро.
    fn wait_for_line(&self, until: Instant) -> Result<(u64, Asker), Error> {
        let state = self.wait_while(self.state(), until, |state| {
            matches!(state.phase, Phase::Arriving | Phase::Away)
        });
        match &state.phase {
            Phase::Here => {
                // Без ответа на приветствие сюда не попадают.
                let welcome = state.welcome.as_ref().ok_or(Error::Disconnected)?;
                let asker = Asker {
                    session: welcome.session.clone(),
                    client: welcome.client,
                    remembers_for: Duration::from_secs(welcome.limits.operations_kept_s),
                };
                Ok((state.turn, asker))
            }
            Phase::Over(over) => Err(over.error()),
            Phase::Arriving | Phase::Away => Err(Error::Disconnected),
        }
    }

    #[cfg(test)]
    fn stop_before_subscribing(&self) {
        let stop = self
            .before_subscribing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(stop) = stop {
            stop();
        }
    }

    /// Просит по связи с этим номером. `None` — она оборвалась раньше ответа.
    pub(super) fn ask_on(
        &self,
        turn: u64,
        message: &mut ClientMessage,
        until: Instant,
    ) -> Result<Option<ServerMessage>, Error> {
        let number = {
            let mut state = self.state();
            let number = state.next_request();
            state.asked.insert(number, Asked::Waiting);
            number
        };
        if let ClientMessage::Request { id, .. } = message {
            *id = number;
        }
        match self.send(turn, message) {
            Ok(()) => {}
            Err(NotSent::Lost) => {
                self.state().asked.remove(&number);
                self.drop_line(turn);
                self.wait_until_it_is_over(turn, until);
                return Ok(None);
            }
            Err(NotSent::TooLarge { bytes, most }) => {
                self.state().asked.remove(&number);
                return Err(too_large(bytes, most).into());
            }
        }
        self.wait_for_answer(number, turn, until)
    }

    /// Писать в связь уже нельзя, а поток, который её читает, мог ещё об этом не узнать.
    fn wait_until_it_is_over(&self, turn: u64, until: Instant) {
        drop(self.wait_while(self.state(), until, |state| {
            state.turn == turn && matches!(state.phase, Phase::Here)
        }));
    }

    fn wait_for_answer(
        &self,
        number: RequestId,
        turn: u64,
        until: Instant,
    ) -> Result<Option<ServerMessage>, Error> {
        let state = self.state();
        let mut state = self.wait_while(state, until, |state| {
            let is_waiting = matches!(state.asked.get(&number), Some(Asked::Waiting));
            is_waiting && state.turn == turn && matches!(state.phase, Phase::Here)
        });
        if let Some(Asked::Answered(answer)) = state.asked.remove(&number) {
            return Ok(Some(*answer));
        }
        match &state.phase {
            Phase::Over(over) => Err(over.error()),
            Phase::Here if state.turn == turn => Err(Error::TooLate),
            _ => Ok(None),
        }
    }

    /// Очередь на подписку: собирают темы и шлют их, только держа её. Иначе собранное раньше, без новой темы, могло бы
    /// уйти последним и заменить у ядра полную подписку.
    fn turn_to_subscribe(&self) -> MutexGuard<'_, ()> {
        self.subscribing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Просит подписку по нынешним темам. `None` — связь оборвалась раньше ответа.
    pub(super) fn subscribe_on(&self, turn: u64) -> Result<Option<Subscription>, Error> {
        let own_turn = self.turn_to_subscribe();
        self.send_subscription(turn, &own_turn)
    }

    fn send_subscription(
        &self,
        turn: u64,
        _own_turn: &MutexGuard<'_, ()>,
    ) -> Result<Option<Subscription>, Error> {
        let until = Instant::now() + self.settings.answer_within;
        let subscribe = {
            let mut state = self.state();
            state.listening.is_changing();
            Subscribe {
                topics: state.listening.topics(),
                after: state.listening.told_up_to(),
            }
        };
        #[cfg(test)]
        self.stop_before_subscribing();
        let mut message = request(Request::Subscribe(subscribe));
        match self.ask_on(turn, &mut message, until)? {
            Some(ServerMessage::Subscribed { event, closed, .. }) => {
                let state = self.state();
                let closed = closed.into_iter();
                Ok(Some(Subscription {
                    from: event,
                    closed: closed
                        .filter(|topic| state.listening.wants(*topic))
                        .collect(),
                }))
            }
            Some(ServerMessage::Refused { refusal, .. }) => Err(refusal.into()),
            Some(_) => Err(Error::Unexpected),
            None => Ok(None),
        }
    }
}

/// Просьба без номера: его даст связь.
pub(crate) fn request(request: Request) -> ClientMessage {
    ClientMessage::Request {
        id: RequestId(0),
        request: Box::new(request),
    }
}

/// Так отказ называет ядро, когда просьба была о прежнем проекте.
const PROJECT_REPLACED: &str = "project.replaced";
/// Чтение, после которого программа знает открытый проект и может решать заново.
const READ_TO_CONTINUE: &str = "situation";

/// Основание этому ядру не годится. Действие всё же посылают, назвав увиденным ноль: о проекте ли оно, знает только ядро, и
/// проектное с нулём оно не исполнит. Остальное с основанием — о проекте всегда. `false` — посылать нельзя.
fn claim_nothing_seen(message: &mut ClientMessage) -> bool {
    let ClientMessage::Request { request, .. } = message else {
        return false;
    };
    let Request::Act(action) = &mut **request else {
        return false;
    };
    action.seen = Some(EventNumber(0));
    true
}

/// Можно ли прислать ещё раз то, что уже посылали. `is_remembered` — ядро помнит и нас, и ответ.
fn may_repeat(message: &ClientMessage, is_remembered: bool) -> Result<(), Error> {
    let ClientMessage::Request { request, .. } = message else {
        return Ok(());
    };
    match &**request {
        // Пробы и начало жеста живут вместе со связью: его больше нет.
        Request::Gesture(
            GestureStep::Begin { .. } | GestureStep::Show { .. } | GestureStep::Cancel { .. },
        )
        | Request::Release { .. } => Err(Error::Disconnected),
        keyed => match key_of(keyed) {
            Some(operation) if !is_remembered => Err(Error::OutcomeUnknown {
                operation: operation.clone(),
            }),
            _ => Ok(()),
        },
    }
}

fn key_of(request: &Request) -> Option<&OperationId> {
    match request {
        Request::Edit(Edit { operation, .. })
        | Request::Undo { operation, .. }
        | Request::Redo { operation, .. }
        | Request::Gesture(GestureStep::Commit { operation, .. })
        | Request::Act(Action { operation, .. }) => Some(operation),
        _ => None,
    }
}

fn too_large(bytes: u64, most: u64) -> Refusal {
    Refusal::new(RefusalCode::OutOfRange)
        .because("message.too_large")
        .with("bytes", bytes)
        .with("most_bytes", most)
}
