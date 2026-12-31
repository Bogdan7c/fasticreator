//! Живая связь: приветствие, ответы по номерам и возвращение после обрыва.
//!
//! Читает связь отдельный поток, по одному на каждую; пишут те, кто просит, по очереди. Ещё один поток возвращает
//! оборвавшуюся. Все трое встречаются в [`State`] под одним замком, а ждут друг друга на одном звонке.
mod asking;
mod keeping;
mod knowledge;
mod news;
mod state;
#[cfg(test)]
mod tests;

pub(crate) use asking::{Sent, request};
pub use news::{News, Return, Subscription};
pub(crate) use state::Decided;

use crate::{
    Entrance, Error, Settings,
    line::{Dial, Incoming, NotSent, Outgoing},
};
pub(crate) use knowledge::Basis;
use protocol::{
    ClientMessage, EventNumber, Greeting, ProjectId, Refusal, RefusalCode, Resume, ServerMessage,
    SessionId, Topic, VERSION, Welcome,
};
use state::{Over, Phase, State};
use std::{
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// Копия стоит указателя.
#[derive(Clone)]
pub(crate) struct Link {
    shared: Arc<Shared>,
    /// Чем ядро ответило на самое первое приветствие.
    first: Arc<Welcome>,
    /// Последняя копия заканчивает разговор. Потоки связи держат `shared`, а это — нет.
    _last: Arc<Last>,
}

struct Last(Arc<Shared>);

impl Drop for Last {
    fn drop(&mut self) {
        self.0.close();
    }
}

struct Shared {
    dial: Box<dyn Dial>,
    entrance: Entrance,
    settings: Settings,
    state: Mutex<State>,
    changed: Condvar,
    /// Пишущая половина нынешней связи и её номер. Замок отдельный: пока один пишет, остальные получают ответы.
    outgoing: Mutex<Option<(u64, Box<dyn Outgoing>)>>,
    /// Подписка одна на всех, и меняют её по очереди.
    subscribing: Mutex<()>,
    /// Останавливает проверку между сбором подписки и её отправкой.
    #[cfg(test)]
    before_subscribing: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn outgoing(&self) -> MutexGuard<'_, Option<(u64, Box<dyn Outgoing>)>> {
        self.outgoing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ждёт звонка, пока верно `wait`, но не дольше `until`.
    fn wait_while<'a>(
        &'a self,
        state: MutexGuard<'a, State>,
        until: Instant,
        mut wait: impl FnMut(&mut State) -> bool,
    ) -> MutexGuard<'a, State> {
        let left = until.saturating_duration_since(Instant::now());
        let waited = self
            .changed
            .wait_timeout_while(state, left, |state| wait(state));
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Пишет в связь с этим номером. Другая уже на её месте — эта потеряна.
    fn send(&self, turn: u64, message: &ClientMessage) -> Result<(), NotSent> {
        let mut outgoing = self.outgoing();
        let own = outgoing.as_mut().filter(|(known, _)| *known == turn);
        let (_, own) = own.ok_or(NotSent::Lost)?;
        own.send(message)
    }

    fn close(&self) {
        self.finish(Over::Closed);
    }

    /// Связи больше не будет: ждущие узнают об этом сразу.
    fn finish(&self, why: Over) {
        let hangup = {
            let mut state = self.state();
            if !matches!(state.phase, Phase::Over(_)) {
                state.phase = Phase::Over(why);
            }
            state.hangup.take()
        };
        self.changed.notify_all();
        if let Some(hangup) = hangup {
            hangup.hang_up();
        }
        // Служба за stdin узнаёт о конце по закрытому концу.
        let outgoing = self.outgoing().take();
        drop(outgoing);
    }
}

impl Link {
    pub fn establish(
        dial: Box<dyn Dial>,
        entrance: Entrance,
        settings: Settings,
    ) -> Result<Self, Error> {
        let resume = settings.resume.clone();
        let shared = Arc::new(Shared {
            dial,
            entrance,
            state: Mutex::new(State::new(settings.news_waiting)),
            settings,
            changed: Condvar::new(),
            outgoing: Mutex::default(),
            subscribing: Mutex::default(),
            #[cfg(test)]
            before_subscribing: Mutex::default(),
        });
        let last = Arc::new(Last(Arc::clone(&shared)));
        let (turn, first) = shared.come_in(resume)?;
        // Ответы владельца нужны библиотеке, даже если программа новостей не слушает; отсюда же известно последнее событие.
        shared.state().listening.listen_too(Topic::Clients);
        shared.subscribe_on(turn)?.ok_or(Error::Disconnected)?;
        keeping::start(&shared).map_err(Error::Unreachable)?;
        Ok(Self {
            shared,
            first: Arc::new(first),
            _last: last,
        })
    }

    pub fn settings(&self) -> &Settings {
        &self.shared.settings
    }

    pub fn welcome(&self) -> Welcome {
        let known = self.shared.state().welcome.clone();
        known.unwrap_or_else(|| Welcome::clone(&self.first))
    }

    /// Основание дела, которое программа готовит сейчас.
    pub fn basis(&self) -> Basis {
        self.shared.state().listening.basis()
    }

    pub fn program_knows(&self, kernel: &SessionId, up_to: EventNumber, project: ProjectId) {
        let mut state = self.shared.state();
        let knowledge = &mut state.listening.knowledge;
        knowledge.program_knows(kernel, up_to, project);
    }

    /// Свою запись программа видит по ответу: открытый проект теперь называется так.
    pub fn project_named(&self, kernel: &SessionId, as_of: EventNumber, project: ProjectId) {
        let mut state = self.shared.state();
        let knowledge = &mut state.listening.knowledge;
        knowledge.named_by_reply(kernel, as_of, project);
    }

    pub fn close(&self) {
        self.shared.close();
    }
}

impl Shared {
    /// Одна попытка подключиться и представиться. Отдаёт номер связи и ответ на приветствие.
    fn come_in(self: &Arc<Self>, resume: Option<Resume>) -> Result<(u64, Welcome), Error> {
        let line = self.dial.dial().map_err(Error::Unreachable)?;
        let turn = {
            let mut state = self.state();
            if let Phase::Over(over) = &state.phase {
                return Err(over.error());
            }
            state.turn += 1;
            state.phase = Phase::Arriving;
            state.arrival = None;
            state.farewell = None;
            state.hangup = Some(line.hangup);
            state.turn
        };
        *self.outgoing() = Some((turn, line.outgoing));
        self.listen(turn, line.incoming)
            .map_err(Error::Unreachable)?;
        let welcome = self.introduce(turn, resume);
        match &welcome {
            Ok(welcome) => {
                if let Some((_, outgoing)) = &mut *self.outgoing() {
                    outgoing.set_largest_message(welcome.limits.largest_message_bytes);
                }
                let mut state = self.state();
                state.welcomed(welcome.clone());
                if matches!(state.phase, Phase::Arriving) {
                    state.phase = Phase::Here;
                }
            }
            Err(_) => self.drop_line(turn),
        }
        self.changed.notify_all();
        welcome.map(|welcome| (turn, welcome))
    }

    fn introduce(&self, turn: u64, resume: Option<Resume>) -> Result<Welcome, Error> {
        let until = Instant::now() + self.settings.answer_within;
        let knock = match &self.entrance {
            Entrance::Knock(knock) => Some(ClientMessage::Knock(knock.clone())),
            Entrance::Vouched => None,
        };
        let hello = ClientMessage::Hello(Greeting {
            version: VERSION,
            name: self.settings.name.clone(),
            resume,
            deliveries: self.settings.deliveries.clone(),
        });
        for message in knock.iter().chain([&hello]) {
            // Дверь могла отказать, не дослушав: её ответ важнее, чем оборванная запись.
            if self.send(turn, message).is_err() {
                break;
            }
        }
        let state = self.state();
        let mut state = self.wait_while(state, until, |state| {
            state.arrival.is_none() && matches!(state.phase, Phase::Arriving)
        });
        match state.arrival.take() {
            Some(Ok(welcome)) => Ok(welcome),
            Some(Err(refusal)) => Err(Error::Refused(refusal)),
            None => Err(match &state.phase {
                Phase::Arriving => Error::TooLate,
                Phase::Over(over) => over.error(),
                Phase::Here | Phase::Away => Error::Disconnected,
            }),
        }
    }

    /// Поток, который читает связь до её конца.
    fn listen(self: &Arc<Self>, turn: u64, mut incoming: Box<dyn Incoming>) -> io::Result<()> {
        let shared = Arc::clone(self);
        let listening = move || {
            // Непонятное сообщение — тоже конец: что пропущено вместе с ним, неизвестно.
            while let Ok(Some(message)) = incoming.receive() {
                if !shared.take(turn, message) {
                    break;
                }
            }
            shared.has_ended(turn);
        };
        let thread = thread::Builder::new().name("editor-link".to_owned());
        thread.spawn(listening).map(drop)
    }

    /// `false` — это уже не та связь.
    fn take(&self, turn: u64, message: ServerMessage) -> bool {
        let mut state = self.state();
        if state.turn != turn || matches!(state.phase, Phase::Over(_)) {
            return false;
        }
        state.take(message);
        drop(state);
        self.changed.notify_all();
        true
    }

    /// Связь закончилась. Просьбам без ответа об этом скажет сама смена фазы.
    fn has_ended(&self, turn: u64) {
        {
            let mut state = self.state();
            if state.turn != turn || matches!(state.phase, Phase::Over(_)) {
                return;
            }
            let is_dismissed = state.farewell.as_deref().is_some_and(is_final);
            state.phase = if is_dismissed {
                let refusal = state.farewell.clone();
                Phase::Over(refusal.map_or(Over::Lost, Over::Refused))
            } else if self.settings.reconnect_for == Duration::ZERO {
                Phase::Over(Over::Lost)
            } else {
                Phase::Away
            };
        }
        self.drop_line(turn);
        self.changed.notify_all();
    }

    fn drop_line(&self, turn: u64) {
        let hangup = {
            let mut state = self.state();
            (state.turn == turn).then(|| state.hangup.take()).flatten()
        };
        if let Some(hangup) = hangup {
            hangup.hang_up();
        }
        let outgoing = {
            let mut outgoing = self.outgoing();
            outgoing.take_if(|(known, _)| *known == turn)
        };
        drop(outgoing);
    }
}

/// После таких слов возвращаться незачем: владелец отключил этого клиента сам.
fn is_final(refusal: &Refusal) -> bool {
    refusal.code == RefusalCode::Forbidden
}
