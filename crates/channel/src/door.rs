//! Дверь целиком: пропуска, пределы и все, кто сейчас подключён.
use crate::{
    book::{Book, Call, Connection, Crowded, Seat, Way},
    bytes::{self, Uninterruptible},
    conversation::Conversation,
    greeting::Trust,
    inside::{self, Inside},
    limits::DoorLimits,
    listener::OpenError,
    local::{self, LocalDoor, LocalPlace},
    pass::{Origin, Pass, Passes},
    pipe::Pipe,
    record,
    renewal::Renewal,
    turned::{Turned, TurnedAway, Why},
    web::{self, WebDoor, WebPlace},
};
use kernel::Session;
use protocol::{ConnectorId, Delivery};
use std::{
    io::{self, Read, Write},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// Дверь. Пока никто не открыл ни одного канала, снаружи в неё не войти. Копия стоит одного указателя.
#[derive(Clone)]
pub struct Door(Arc<Shared>);

pub(crate) struct Shared {
    pub session: Session,
    /// Какими путями дверь умеет отдавать кадры и звук.
    pub deliveries: Vec<Delivery>,
    limits: Mutex<DoorLimits>,
    passes: Mutex<Passes>,
    renewal: Renewal,
    book: Arc<Book>,
    turned: Turned,
}

impl Shared {
    pub fn limits(&self) -> DoorLimits {
        *self.limits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn passes(&self) -> MutexGuard<'_, Passes> {
        self.passes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Впускают ли назвавшего секрет — только по свежему списку: его могли поменять только что и в другой программе. По старому
    /// нельзя ни отказать (коннектор завели, секрет сменили), ни впустить (права урезали или расширили, программу отключили —
    /// вошедший получил бы прежние).
    pub fn is_let_in(&self, by: impl Fn(&Passes) -> bool) -> bool {
        if by(&self.passes()) {
            // Секрет верный, это свой: за списком идут сразу, паузу от стука чужаков ему отсиживать незачем.
            self.renewal.renew_now();
            return by(&self.passes());
        }
        self.is_expected(&by)
    }

    /// То же для того, кто секрета ещё не назвал (предзапрос браузера). Прав он этим не получает, поэтому за списком ходят,
    /// только чтобы не отказать по старому, и нечасто.
    pub fn is_expected(&self, by: impl Fn(&Passes) -> bool) -> bool {
        by(&self.passes()) || (self.renewal.renew() && by(&self.passes()))
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    pub fn seat(&self, way: Way, call: Arc<Call>) -> Result<Seat, Crowded> {
        let seat = self.book.seat(way, call, &self.limits());
        seat.inspect_err(|_| self.turn_away(Why::Crowded, way, None, None))
    }

    pub fn turn_away(
        &self,
        why: Why,
        way: Way,
        page: Option<Origin>,
        connector: Option<ConnectorId>,
    ) {
        record::turned_away(way, why);
        self.turned.note(why, way, page, connector);
    }
}

impl Door {
    pub fn new(session: Session, limits: DoorLimits, deliveries: Vec<Delivery>) -> Self {
        Self(Arc::new(Shared {
            session,
            deliveries,
            limits: Mutex::new(limits),
            passes: Mutex::default(),
            renewal: Renewal::default(),
            book: Arc::default(),
            turned: Turned::default(),
        }))
    }

    /// Новые пределы действуют на тех, кто ещё придёт.
    pub fn set_limits(&self, limits: DoorLimits) {
        *self.0.limits.lock().unwrap_or_else(PoisonError::into_inner) = limits;
    }

    /// Все пропуска заново. С теми, кого по новым не пустили бы, связь рвётся сразу, даже посреди сообщения.
    pub fn set_passes(&self, passes: Vec<Pass>) {
        *self.0.passes() = Passes::new(passes);
        self.0.book.end_unwelcome(|proof, secret, page| {
            let passes = self.0.passes();
            passes.still_admits(&proof.connector, secret, page)
        });
    }

    /// Кто принесёт свежие пропуска, когда по нынешним кого-то не пускают: вызов сам зовёт [`set_passes`](Self::set_passes),
    /// если список поменялся. Чаще нескольких раз в секунду его не позовут, сколько бы чужаков ни стучалось.
    pub fn renew_passes_by(&self, renew: impl Fn() + Send + Sync + 'static) {
        self.0.renewal.by(Box::new(renew));
    }

    pub fn connections(&self) -> Vec<Connection> {
        self.0.book.connections()
    }

    /// Кого не пустили. Последние — в конце.
    pub fn turned_away(&self) -> Vec<TurnedAway> {
        self.0.turned.all()
    }

    pub fn forget_turned_away(&self) {
        self.0.turned.forget();
    }

    /// Прощается со всеми: каждому отвечают на то, что он успел прислать, рассказывают, что случилось, и закрывают связь. Кто не
    /// дослушал за `at_most`, с тем её рвут.
    pub fn part_with_all(&self, at_most: Duration) {
        self.0.book.part_with_all();
        self.0.book.wait_until_empty(at_most);
        self.end_all();
    }

    /// Рвёт все связи. Каналы остаются открытыми: их закрывает тот, кто открыл.
    pub fn end_all(&self) {
        self.0.book.end_all();
    }

    /// Ждёт, пока вошедшие доделают начатое. `false` — не дождался.
    pub fn wait_until_empty(&self, at_most: Duration) -> bool {
        self.0.book.wait_until_empty(at_most)
    }

    /// Разговор строками по потокам, которые дала сама программа: stdin и stdout. Секрета не спрашивает: чей это поток, знает
    /// программа. Занимает вызвавший поток, пока разговор не кончится.
    pub fn converse(
        &self,
        from: impl Read + Send + 'static,
        to: impl Write + Send + 'static,
        connector: ConnectorId,
    ) -> io::Result<()> {
        let conversation = self.vouched(Way::Streams, connector)?;
        conversation.hold(bytes::over_streams(from, to));
        Ok(())
    }

    /// Разговор внутри программы, без перевода в текст. Клиенту отдают оба его конца.
    pub fn join_inside(&self, connector: ConnectorId) -> io::Result<Inside> {
        let conversation = self.vouched(Way::Inside, connector)?;
        let (inside, pipe) = inside::pair(self.0.limits().stalled_after);
        start(conversation, pipe)?;
        Ok(inside)
    }

    fn vouched(&self, way: Way, connector: ConnectorId) -> io::Result<Conversation> {
        let call = Call::new(Box::new(Uninterruptible));
        let seat = self.0.seat(way, call);
        let seat = seat.map_err(|_| io::Error::other("the door has no room for one more"))?;
        Ok(Conversation {
            door: Arc::clone(&self.0),
            seat,
            way,
            trust: Trust::Vouched(connector),
            until: Instant::now() + self.0.limits().greet_within,
        })
    }

    /// Открывает локальный канал. Закрывает его тот, кто отпустит ответ.
    pub fn open_local(&self, place: &LocalPlace) -> Result<LocalDoor, OpenError> {
        local::open(&self.0, place)
    }

    /// Открывает веб-канал: слушает только этот компьютер.
    pub fn open_web(&self, place: WebPlace) -> Result<WebDoor, OpenError> {
        web::open(&self.0, place)
    }
}

/// Ведёт разговор в своём потоке.
pub(crate) fn start(conversation: Conversation, pipe: Pipe) -> io::Result<()> {
    spawn(move || conversation.hold(pipe))
}

pub(crate) fn spawn(holding: impl FnOnce() + Send + 'static) -> io::Result<()> {
    let thread = thread::Builder::new().name("door".to_owned());
    thread.spawn(holding).map(drop)
}
