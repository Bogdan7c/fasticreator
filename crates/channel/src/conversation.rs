//! Разговор: один поток читает просьбы, другой исполняет их по порядку и рассказывает новости.
use crate::{
    book::{Call, Seat, Way},
    door::Shared,
    greeting::{Greeter, Trust, Unwelcome},
    limits::{DoorLimits, LINGER, STRANGER_BYTES},
    pipe::{Arrived, Ended, Incoming, Outgoing, Pipe, Stage, Waiting, malformed, too_large},
    record,
};
use kernel::{Ear, Link, Session, reasons};
use protocol::{ClientMessage, Refusal, Request, RequestId, ServerMessage};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Сколько событий рассказывать, прежде чем снова посмотреть, нет ли просьб. Не настройка: предел очереди событий у ядра свой.
const NEWS_AT_ONCE: usize = 64;

/// Звонка ждут без срока. Число лишь держит сон конечным: проснувшись, поток тут же засыпает снова.
const UNTIL_THE_BELL: Duration = Duration::from_secs(3600);

/// Как часто смотреть, не ушёл ли тот, чьи просьбы уже не помещаются. Не настройка: столько лишнего посчитают для ушедшего, а
/// смотрят, только пока места нет.
const LOOKS_IF_GONE: Duration = Duration::from_millis(100);

/// Что ещё не отвечено, по порядку.
enum Due {
    Ask(RequestId, Box<Request>),
    /// Ответ, который канал составил сам: ядру такую просьбу не показать.
    Say(Box<ServerMessage>),
}

enum Next {
    Due(Due),
    Nothing,
    /// Просьб больше не будет, и на все отвечено.
    Over,
}

/// Взяли ли просьбу.
enum Put {
    Taken,
    /// Места всё ещё нет, и просьба вернулась.
    Full(Due),
    /// Разговор кончился.
    Over,
}

/// Просьбы между двумя потоками. Их не больше предела: дальше у клиента просто не читают.
struct Requests {
    state: Mutex<RequestsState>,
    has_room: Condvar,
    most: usize,
}

#[derive(Default)]
struct RequestsState {
    waiting: VecDeque<Due>,
    /// Вместе с той, что исполняется.
    unanswered: usize,
    is_over: bool,
}

impl Requests {
    fn new(most: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::default(),
            has_room: Condvar::new(),
            most: most.max(1),
        })
    }

    fn state(&self) -> MutexGuard<'_, RequestsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ждёт места не дольше `at_most`.
    fn put(&self, due: Due, at_most: Duration) -> Put {
        let full = |state: &mut RequestsState| state.unanswered >= self.most && !state.is_over;
        let waited = self
            .has_room
            .wait_timeout_while(self.state(), at_most, full);
        let (mut state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if state.is_over {
            return Put::Over;
        }
        if state.unanswered >= self.most {
            return Put::Full(due);
        }
        state.waiting.push_back(due);
        state.unanswered += 1;
        Put::Taken
    }

    fn next(&self) -> Next {
        let mut state = self.state();
        match state.waiting.pop_front() {
            Some(due) => Next::Due(due),
            None if state.is_over => Next::Over,
            None => Next::Nothing,
        }
    }

    fn answered(&self) {
        self.state().unanswered -= 1;
        self.has_room.notify_one();
    }

    /// Новых не будет. Принятое ещё исполнят.
    fn finish(&self) {
        self.state().is_over = true;
        self.has_room.notify_all();
    }

    /// Говорить не с кем: принятое, но не начатое, бросают. Клиент повторит его тем же ключом.
    fn drop_all(&self) {
        let dropped = std::mem::take(&mut self.state().waiting);
        self.finish();
        drop(dropped);
    }
}

/// Место клиента в ядре. Освобождается, чем бы разговор ни кончился.
struct Place {
    /// Только это место сессию и держит. Остальные, кто о ней знает, держатся за него слабо: читатель чужого потока может висеть и
    /// после того, как клиента отключили, а проект с кадрами к тому времени обязаны освободиться.
    session: Arc<Session>,
    link: Link,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.session.disconnect(self.link);
    }
}

/// Одно подключение от приветствия до конца. Занимает вызвавший поток.
pub(crate) struct Conversation {
    pub door: Arc<Shared>,
    pub seat: Seat,
    pub way: Way,
    pub trust: Trust,
    /// К этому мигу подключение обязано представиться.
    pub until: Instant,
}

impl Conversation {
    pub fn hold(self, pipe: Pipe) {
        let Pipe {
            mut incoming,
            mut outgoing,
            waiting,
        } = pipe;
        let limits = self.door.limits();
        incoming.enter(Stage::Greeting { until: self.until }, STRANGER_BYTES);
        let greeter = Greeter {
            door: &self.door,
            seat: &self.seat,
            way: self.way,
            trust: &self.trust,
        };
        let joined = match greeter.greet(incoming.as_mut()) {
            Ok(joined) => joined,
            Err(Unwelcome::Gone) => return,
            Err(Unwelcome::Refused(refusal)) => {
                say_goodbye(outgoing.as_mut(), incoming.as_mut(), *refusal);
                return;
            }
        };
        let place = Place {
            session: Arc::new(self.door.session.clone()),
            link: joined.link,
        };
        record::came_in(self.way, joined.link.client());
        self.seat.call.speaker_wakes_by(joined.ear.waker());
        let (session, link) = (Arc::downgrade(&place.session), joined.link);
        self.seat.call.stops_delivery_by(move || {
            // Места в ядре больше нет — и делать для него нечего.
            if let Some(session) = session.upgrade() {
                session.stop_delivering(link);
            }
        });
        incoming.enter(talking(&limits), limits.largest_message_bytes);
        let requests = Requests::new(limits.requests_at_once);
        let reader = Reader {
            incoming,
            requests: Arc::clone(&requests),
            call: Arc::clone(&self.seat.call),
        };
        let Ok(reader) = reader.start() else {
            return;
        };
        let mut speaker = Speaker {
            place,
            ear: joined.ear,
            outgoing,
            requests,
            call: Arc::clone(&self.seat.call),
        };
        let ending = match speaker.say(ServerMessage::Welcome(joined.welcome)) {
            Ok(()) => speaker.speak(),
            Err(ending) => ending,
        };
        speaker.end(ending, reader, waiting);
    }
}

const fn talking(limits: &DoorLimits) -> Stage {
    Stage::Talking {
        stalled_after: limits.stalled_after,
        silence: limits.silence,
    }
}

fn say_goodbye(outgoing: &mut dyn Outgoing, incoming: &mut dyn Incoming, refusal: Refusal) {
    let last = ServerMessage::Refused { id: None, refusal };
    if outgoing.send(last).is_ok() {
        outgoing.finish();
        incoming.discard(LINGER);
    }
}

struct Reader {
    incoming: Box<dyn Incoming>,
    requests: Arc<Requests>,
    call: Arc<Call>,
}

impl Reader {
    fn start(mut self) -> io::Result<JoinHandle<()>> {
        let reading = move || self.read();
        thread::Builder::new()
            .name("door-reader".to_owned())
            .spawn(reading)
    }

    fn read(&mut self) {
        loop {
            let due = match self.incoming.receive() {
                Ok(Arrived::Message(ClientMessage::Request { id, request })) => {
                    Due::Ask(id, request)
                }
                Ok(Arrived::Message(_)) => {
                    refused(None, malformed("this connection is already greeted"))
                }
                Ok(Arrived::Unreadable { id, refusal }) => refused(id, *refusal),
                Err(ended) => {
                    self.end(ended);
                    return;
                }
            };
            if !self.pass_on(due) {
                return;
            }
        }
    }

    /// Отдаёт просьбу тому, кто исполняет. `false` — разговор кончился.
    ///
    /// Пока места нет, канала не читают, и о конце собеседника спрашивают отдельно: он мог прислать много долгих просьб и уйти.
    fn pass_on(&mut self, mut due: Due) -> bool {
        let mut is_gone = false;
        loop {
            due = match self.requests.put(due, LOOKS_IF_GONE) {
                Put::Taken => break,
                Put::Over => return false,
                Put::Full(back) => back,
            };
            if !is_gone && self.incoming.is_gone() {
                is_gone = true;
                self.call.nobody_hears();
            }
        }
        self.call.wake_speaker();
        true
    }

    fn end(&mut self, ended: Ended) {
        match ended {
            Ended::Finished => self.requests.finish(),
            Ended::TooLarge { most } => {
                // Где кончается это сообщение, неизвестно: ответить можно, а слушать дальше нечего.
                self.pass_on(refused(None, too_large(most)));
                self.requests.finish();
            }
            Ended::Lost | Ended::Late => {
                self.requests.drop_all();
                self.call.nobody_hears();
            }
        }
        self.call.wake_speaker();
        match ended {
            Ended::TooLarge { .. } => self.incoming.discard(LINGER),
            // Закончил говорить — ответов он ещё ждёт. Ушёл совсем — начатую правку доделают, а рисовать уже некому.
            Ended::Finished if self.incoming.wait_until_gone() => self.call.nobody_hears(),
            _ => {}
        }
    }
}

fn refused(id: Option<RequestId>, refusal: Refusal) -> Due {
    Due::Say(Box::new(ServerMessage::Refused { id, refusal }))
}

struct Speaker {
    place: Place,
    ear: Ear,
    outgoing: Box<dyn Outgoing>,
    requests: Arc<Requests>,
    call: Arc<Call>,
}

/// Чем кончился разговор со стороны того, кто отвечает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// На всё отвечено, или клиенту сказали, что его здесь больше нет.
    Told,
    /// Писать некуда или незачем: связь оборвали.
    Cut,
}

impl Speaker {
    fn say(&mut self, message: ServerMessage) -> Result<(), Ending> {
        if self.call.is_over() {
            return Err(Ending::Cut);
        }
        self.outgoing.send(message).map_err(|_| Ending::Cut)
    }

    fn speak(&mut self) -> Ending {
        loop {
            if let Err(ending) = self.take_turn() {
                return ending;
            }
        }
    }

    /// Одна просьба и пачка новостей: ни те, ни другие не ждут, пока другие кончатся.
    fn take_turn(&mut self) -> Result<(), Ending> {
        // О разрыве обычно говорит читатель, но чужой поток байтов его не разбудит: здесь спрашивают сами, даже когда сказать
        // нечего.
        if self.call.is_over() {
            return Err(Ending::Cut);
        }
        // Спрашивают раньше, чем читают новости: о том, что случилось до прощания, ещё расскажут.
        let is_parting = self.call.is_parting();
        let next = self.requests.next();
        let is_idle = matches!(next, Next::Nothing);
        match next {
            Next::Due(due) => {
                self.answer(due)?;
                self.requests.answered();
            }
            Next::Nothing => {}
            Next::Over => return Err(Ending::Told),
        }
        let has_more = self.tell_news()?;
        if is_idle && !has_more {
            if is_parting {
                return Err(Ending::Told);
            }
            self.ear.wait_for_news(UNTIL_THE_BELL);
        }
        Ok(())
    }

    fn answer(&mut self, due: Due) -> Result<(), Ending> {
        // Связь оборвал владелец: просьбу, которая ещё ждала, исполнять уже нельзя.
        if self.call.is_over() {
            return Err(Ending::Cut);
        }
        let answer = match due {
            Due::Ask(id, request) => self.place.session.handle(self.place.link, id, *request),
            Due::Say(answer) => *answer,
        };
        self.say(answer)
    }

    /// Отвечает, осталось ли ещё.
    fn tell_news(&mut self) -> Result<bool, Ending> {
        let Place { session, link } = &self.place;
        let batch = match session.read_events(*link, NEWS_AT_ONCE) {
            Ok(batch) => batch,
            Err(refusal) if refusal.reason.as_deref() == Some(reasons::NOT_SUBSCRIBED) => {
                return Ok(false);
            }
            // Владелец отключил клиента, или тот вернулся через другую связь.
            Err(refusal) => {
                self.say(ServerMessage::Refused { id: None, refusal })?;
                return Err(Ending::Told);
            }
        };
        let has_more = batch.has_more;
        let is_silent = batch.gap.is_none() && batch.events.is_empty() && batch.thinned == 0;
        if !is_silent {
            for message in batch.into_messages() {
                self.say(message)?;
            }
        }
        Ok(has_more)
    }

    fn end(self, ending: Ending, reader: JoinHandle<()>, waiting: Waiting) {
        let Self {
            place,
            mut outgoing,
            requests,
            call,
            ..
        } = self;
        // Место в ядре освобождают сразу: читатель ещё может дочитывать то, что клиент успел прислать.
        drop(place);
        requests.drop_all();
        if ending == Ending::Told {
            outgoing.finish();
            // Прощаются разом со всеми, и ждать каждого некогда: сказанное уже в пути.
            if waiting == Waiting::Interruptible && !call.is_parting() {
                // Последний ответ должен дойти: связь закрывают, когда клиент закроет её сам или выйдет срок.
                wait_for(&reader, LINGER);
            }
        }
        call.end();
        if waiting == Waiting::Interruptible && reader.join().is_err() {
            eprintln!("Поток, читавший чужую программу, упал");
        }
    }
}

/// Ждёт поток не дольше срока.
fn wait_for(thread: &JoinHandle<()>, at_most: Duration) {
    const LOOK_AGAIN: Duration = Duration::from_millis(5);
    let end = Instant::now() + at_most;
    while !thread.is_finished() && Instant::now() < end {
        thread::sleep(LOOK_AGAIN);
    }
}
