//! Учёт подключений: сколько их, кто они и как оборвать любое из другого потока.
use crate::{
    limits::DoorLimits,
    pass::{Origin, SecretPrint},
    pipe::Hangup,
};
use kernel::Waker;
use protocol::{ClientId, ConnectorId};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Каким путём пришли.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    /// Локальный канал.
    Local,
    /// Поток байтов, который дала сама программа: stdin и stdout.
    Streams,
    Web,
    /// Свой код внутри программы.
    Inside,
}

/// Одно подключение глазами владельца.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    pub way: Way,
    /// `None` — ещё не представился.
    pub client: Option<ClientId>,
    pub connector: Option<ConnectorId>,
    /// Страница, с которой пришёл браузер.
    pub page: Option<Origin>,
    pub since: SystemTime,
}

/// Одна связь: её состояние видят оба её потока и тот, кто её рвёт.
pub(crate) struct Call {
    is_over: AtomicBool,
    is_parting: AtomicBool,
    line: Box<dyn Hangup>,
    /// Будит того, кто отвечает клиенту.
    speaker: OnceLock<Waker>,
    /// Бросает то, что делают для клиента, который ничего больше не услышит.
    delivery: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl Call {
    pub fn new(line: Box<dyn Hangup>) -> Arc<Self> {
        Arc::new(Self {
            is_over: AtomicBool::new(false),
            is_parting: AtomicBool::new(false),
            line,
            speaker: OnceLock::new(),
            delivery: OnceLock::new(),
        })
    }

    /// Рвёт связь. Новых просьб по ней не исполнят и нового не расскажут, даже если собеседник всё ещё читает.
    pub fn end(&self) {
        self.is_over.store(true, Ordering::Release);
        self.line.hang_up();
        self.nobody_hears();
        self.wake_speaker();
    }

    /// Просит закончить самим: на пришедшее ответить, о случившемся рассказать и закрыть связь.
    pub fn part(&self) {
        self.is_parting.store(true, Ordering::Release);
        self.wake_speaker();
    }

    pub fn is_parting(&self) -> bool {
        self.is_parting.load(Ordering::Acquire)
    }

    /// Собеседник ушёл совсем или его отключили. Тот, кто отвечает, может в это время долго считать кадр или звук, и сам об
    /// этом не узнает: считать велят перестать отсюда.
    pub fn nobody_hears(&self) {
        if let Some(stop) = self.delivery.get() {
            stop();
        }
    }

    pub fn stops_delivery_by(&self, stop: impl Fn() + Send + Sync + 'static) {
        // Заводят его один раз, после приветствия.
        let _ = self.delivery.set(Box::new(stop));
    }

    pub fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }

    pub fn speaker_wakes_by(&self, waker: Waker) {
        // Заводят его один раз, после приветствия.
        let _ = self.speaker.set(waker);
    }

    pub fn wake_speaker(&self) {
        if let Some(waker) = self.speaker.get() {
            waker.wake();
        }
    }
}

/// Чем подключение доказало, чьё оно.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Proof {
    pub connector: ConnectorId,
    /// `None` — за него ручается сама программа.
    pub secret: Option<SecretPrint>,
}

struct Entry {
    call: Arc<Call>,
    way: Way,
    page: Option<Origin>,
    proof: Option<Proof>,
    client: Option<ClientId>,
    since: SystemTime,
}

#[derive(Default)]
struct Entries {
    list: BTreeMap<u64, Entry>,
    last: u64,
}

#[derive(Default)]
pub(crate) struct Book {
    entries: Mutex<Entries>,
    changed: Condvar,
}

/// Место подключения. Освобождается вместе с ним, чем бы разговор ни кончился.
pub(crate) struct Seat {
    book: Arc<Book>,
    number: u64,
    pub call: Arc<Call>,
}

/// Мест нет.
#[derive(Debug)]
pub(crate) struct Crowded;

impl Book {
    fn entries(&self) -> MutexGuard<'_, Entries> {
        // Записи независимы: упавший поток оставил после себя целую.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn seat(
        self: &Arc<Self>,
        way: Way,
        call: Arc<Call>,
        limits: &DoorLimits,
    ) -> Result<Seat, Crowded> {
        let mut entries = self.entries();
        let strangers = entries.list.values().filter(|one| one.client.is_none());
        if entries.list.len() >= limits.connections || strangers.count() >= limits.strangers {
            return Err(Crowded);
        }
        entries.last += 1;
        let number = entries.last;
        let entry = Entry {
            call: Arc::clone(&call),
            way,
            page: None,
            proof: None,
            client: None,
            since: SystemTime::now(),
        };
        entries.list.insert(number, entry);
        Ok(Seat {
            book: Arc::clone(self),
            number,
            call,
        })
    }

    pub fn connections(&self) -> Vec<Connection> {
        let entries = self.entries();
        // Кем назвался тот, кого ещё не пустили, не повторяют: в это поле по ошибке вставляют и секрет.
        let proven = |entry: &Entry| {
            let proof = entry.proof.as_ref().filter(|_| entry.client.is_some());
            proof.map(|proof| proof.connector.clone())
        };
        let all = entries.list.values().map(|entry| Connection {
            way: entry.way,
            client: entry.client,
            connector: proven(entry),
            page: entry.page.clone(),
            since: entry.since,
        });
        all.collect()
    }

    /// Связи, которые подходят. `page` и `proof` — чем подключение себя назвало.
    fn calls(&self, goes: impl Fn(&Entry) -> bool) -> Vec<Arc<Call>> {
        let entries = self.entries();
        let calls = entries.list.values().filter(|entry| goes(entry));
        calls.map(|entry| Arc::clone(&entry.call)).collect()
    }

    fn end_where(&self, goes: impl Fn(&Entry) -> bool) {
        self.calls(goes).iter().for_each(|call| call.end());
    }

    pub fn part_with_all(&self) {
        self.calls(|_| true).iter().for_each(|call| call.part());
    }

    pub fn end_way(&self, way: Way) {
        self.end_where(|entry| entry.way == way);
    }

    pub fn end_all(&self) {
        self.end_where(|_| true);
    }

    /// Рвёт связь с теми, кого по нынешним пропускам не пустили бы.
    pub fn end_unwelcome(&self, still: impl Fn(&Proof, SecretPrint, Option<&Origin>) -> bool) {
        self.end_where(|entry| {
            let proof = entry.proof.as_ref();
            proof.is_some_and(|proof| {
                let secret = proof.secret;
                secret.is_some_and(|secret| !still(proof, secret, entry.page.as_ref()))
            })
        });
    }

    /// Ждёт, пока вошедшие закончат начатое. `false` — не дождался. Кто не представился, ничего начать не мог, и ждать его
    /// незачем: он может молчать сколько угодно.
    pub fn wait_until_empty(&self, at_most: Duration) -> bool {
        let is_busy = |entries: &mut Entries| {
            let mut entries = entries.list.values();
            entries.any(|entry| entry.client.is_some())
        };
        let waited = self
            .changed
            .wait_timeout_while(self.entries(), at_most, is_busy);
        let (mut entries, _) = waited.unwrap_or_else(PoisonError::into_inner);
        !is_busy(&mut entries)
    }
}

impl Seat {
    fn change(&self, how: impl FnOnce(&mut Entry)) {
        if let Some(entry) = self.book.entries().list.get_mut(&self.number) {
            how(entry);
        }
    }

    pub fn came_from(&self, page: Option<Origin>) {
        self.change(|entry| entry.page = page);
    }

    /// Записывают раньше, чем сверяют: отобрали пропуск посреди сверки — связь рвётся и тогда.
    pub fn claims(&self, proof: Proof) {
        self.change(|entry| entry.proof = Some(proof));
    }

    pub fn is_client(&self, client: ClientId) {
        self.change(|entry| entry.client = Some(client));
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.book.entries().list.remove(&self.number);
        self.book.changed.notify_all();
    }
}
