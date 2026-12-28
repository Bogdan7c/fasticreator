//! Просьба и ответ на неё, даже если связь по дороге оборвалась.
use super::{
    Link, News, Shared, Subscription,
    state::{Asked, Decided, Phase},
};
use crate::{Error, line::NotSent};
use protocol::{
    Action, ClientId, ClientMessage, Edit, EventNumber, GestureStep, Job, JobId, OperationId,
    QuestionId, Refusal, RefusalCode, Request, RequestId, ServerMessage, SessionId, Subscribe,
    Topic,
};
use std::{
    sync::PoisonError,
    time::{Duration, Instant},
};

/// Чьими глазами ядро видит просьбу: ключи повтора действуют только у одного клиента одного ядра.
type Asker = (Option<SessionId>, Option<ClientId>);

impl Link {
    /// Просит и ждёт ответа. Оборвалась связь — просит ещё раз: ключ у просьбы прежний, и второй раз её не исполнят.
    pub fn ask(&self, message: &mut ClientMessage) -> Result<ServerMessage, Error> {
        let shared = &self.shared;
        let until = Instant::now() + shared.settings.answer_within;
        let mut asked_by: Option<Asker> = None;
        loop {
            let (turn, asker) = shared.wait_for_line(until)?;
            if let Some(former) = &asked_by {
                may_repeat(message, *former == asker)?;
            }
            asked_by = Some(asker);
            if let Some(answer) = shared.ask_on(turn, message, until)? {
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
        let _turn_to_change = shared
            .subscribing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        change(shared);
        let until = Instant::now() + shared.settings.answer_within;
        loop {
            let (turn, _) = shared.wait_for_line(until)?;
            // Связь оборвалась — подпишет уже тот, кто её возвращает, но ответ нужен и здесь.
            if let Some(begun) = shared.subscribe_on(turn)? {
                return Ok(begun);
            }
        }
    }

    /// Ждёт новости. `None` — за это время ничего не случилось.
    pub fn next_news(&self, within: Duration) -> Result<Option<News>, Error> {
        let until = Instant::now() + within;
        let mut news = None;
        let state = self.shared.state();
        let state = self.shared.wait_while(state, until, |state| {
            news = state.news.pop();
            news.is_none() && !matches!(state.phase, Phase::Over(_))
        });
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

    /// Начинает следить за работой.
    pub fn watch_job(&self, job: JobId) -> Result<(), Error> {
        self.shared.state().jobs.insert(job, None);
        self.listen_too(Topic::Jobs)
    }

    pub fn forget_job(&self, job: JobId) {
        self.shared.state().jobs.remove(&job);
    }

    /// Сколько раз события рвались: услышанное до разрыва надо перечитать.
    pub fn gaps(&self) -> u64 {
        self.shared.state().gaps
    }

    /// Ждёт следующего известия о работе. `None` — события рвались, и о ней надо спросить заново.
    pub fn next_word_of(&self, job: JobId, gaps: u64) -> Result<Option<Job>, Error> {
        let mut word = None;
        loop {
            let until = Instant::now() + self.settings().answer_within;
            let state = self.shared.state();
            let state = self.shared.wait_while(state, until, |state| {
                word = state.jobs.get_mut(&job).and_then(Option::take);
                word.is_none() && state.gaps == gaps && !matches!(state.phase, Phase::Over(_))
            });
            match (word.take(), &state.phase) {
                (Some(word), _) => return Ok(Some(word)),
                (None, Phase::Over(over)) => return Err(over.error()),
                (None, _) if state.gaps != gaps => return Ok(None),
                // Работа идёт сколько идёт.
                (None, _) => {}
            }
        }
    }
}

impl Shared {
    fn wait_for_line(&self, until: Instant) -> Result<(u64, Asker), Error> {
        let state = self.wait_while(self.state(), until, |state| {
            matches!(state.phase, Phase::Arriving | Phase::Away)
        });
        match &state.phase {
            Phase::Here => {
                let welcome = state.welcome.as_ref();
                let asker = (
                    welcome.map(|known| known.session.clone()),
                    welcome.map(|known| known.client),
                );
                Ok((state.turn, asker))
            }
            Phase::Over(over) => Err(over.error()),
            Phase::Arriving | Phase::Away => Err(Error::Disconnected),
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

    /// Просит подписку по нынешним темам. `None` — связь оборвалась раньше ответа.
    pub(super) fn subscribe_on(&self, turn: u64) -> Result<Option<Subscription>, Error> {
        let until = Instant::now() + self.settings.answer_within;
        let subscribe = {
            let mut state = self.state();
            state.listening.is_changing();
            Subscribe {
                topics: state.listening.topics(),
                after: state.listening.told_up_to(),
            }
        };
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

/// Можно ли прислать ещё раз то, на что не ответили. `is_same` — ядро помнит нас прежними.
fn may_repeat(message: &ClientMessage, is_same: bool) -> Result<(), Error> {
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
            Some(operation) if !is_same => Err(Error::OutcomeUnknown {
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
