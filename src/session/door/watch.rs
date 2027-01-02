//! Что делают подключённые: последнее дело каждого коннектора и когда его видели. Поток слушает новости ядра от имени владельца
//! и живёт, только пока дверь открыта.
use super::{admission::Admission, connectors::FILE_NAME};
use crate::{
    disk_news::{DiskNews, Heard, Places},
    session::connect_owner,
};
use kernel::{Answer, Ear, Link, Session, Waker};
use protocol::{
    ClientId, ClientKind, ConnectorId, Event, EventBody, Request, RequestId, Revision,
    ServerMessage, ShelfName, Topic,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

/// Как сторож представляется ядру.
const NAME: &str = "Door keeper";

/// Сколько новостей брать за раз. Не настройка: очередь всё равно вычитывают до конца.
const NEWS_AT_ONCE: usize = 256;

/// Как часто смотреть, не поменял ли список коннекторов другой редактор, если система о переменах на диске не расскажет: папка на сетевом диске, и отключили программу с
/// другого компьютера. Не настройка: столько отключённая в одном окне программа продержится в другом, и дольше ей там делать нечего.
const LOOKS_AT_THE_LIST: Duration = Duration::from_secs(1);

/// Сколько ждать сторожа, которому велели уйти. Не настройка: он уходит между двумя новостями, а дольше ждёт только диска.
const ENDS_WITHIN: Duration = Duration::from_millis(250);

/// А расскажет — смотрят сразу после новости, и редкий взгляд остаётся на случай, если она потерялась.
const LOOKS_IN_SILENCE: Duration = Duration::from_secs(10);

/// Пока жив хоть один держатель, список сверяют не реже раза в [`LOOKS_AT_THE_LIST`], обещала система рассказывать о переменах или
/// нет. Берёт его тот, у кого отзыв не может ждать редкого взгляда на случай потерянной новости: запись с микрофона по просьбе программы.
#[derive(Clone, Debug)]
pub struct Hurry(
    /// Держат ради самого счёта ссылок.
    #[allow(dead_code)]
    Arc<()>,
);

/// Держатели [`Hurry`]. Живёт у двери, а не у сторожа: сторожа за это время могут остановить и завести заново.
#[derive(Default)]
pub(super) struct Urgency(Arc<()>);

impl Urgency {
    pub fn take(&self) -> Hurry {
        Hurry(Arc::clone(&self.0))
    }
}

/// Кто отвечает на вопросы ядра.
#[derive(Clone)]
pub enum OwnerIs {
    /// Человек у окна. Вызов будит окно: в двери что-то переменилось.
    AtTheWindow(Arc<dyn Fn() + Send + Sync>),
    /// Окна нет, и спросить некого: ответ — нет, и сразу, а не когда выйдет срок.
    Away,
}

/// Последнее, что сделал коннектор.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deed {
    pub client: ClientId,
    pub what: What,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// Правка: как её зовут в истории и скольких объектов она коснулась.
    Edited {
        label: String,
        objects: usize,
        revision: Revision,
    },
    /// Отменил или вернул своё.
    SteppedBack { objects: usize, revision: Revision },
    /// Действие вне документа: «project.save».
    Acted {
        action: String,
        /// Личная полка, о которой оно.
        shelf: Option<ShelfName>,
    },
}

#[derive(Default)]
struct Known {
    /// Чей это клиент. Ушедших не забывают: последнее дело остаётся на виду.
    clients: BTreeMap<ClientId, ConnectorId>,
    deeds: BTreeMap<ConnectorId, Deed>,
    seen: BTreeMap<ConnectorId, SystemTime>,
}

pub(super) struct Watch {
    session: Session,
    pub owner: Link,
    known: Arc<Mutex<Known>>,
    is_over: Arc<AtomicBool>,
    waker: Waker,
    /// Сторож кончил: ждут его не сколько угодно.
    has_ended: Receiver<()>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(
        session: &Session,
        admission: &Arc<Admission>,
        folder: Option<&Path>,
        owner_is: OwnerIs,
        urgency: &Urgency,
    ) -> anyhow::Result<Self> {
        let topics = vec![Topic::Document, Topic::Clients];
        let joined = connect_owner(session, NAME, ClientKind::Program, topics)?;
        let known = Arc::<Mutex<Known>>::default();
        let is_over = Arc::new(AtomicBool::new(false));
        let waker = joined.ear.waker();
        let watcher = Watcher {
            session: session.clone(),
            owner: joined.link,
            known: Arc::clone(&known),
            admission: Arc::clone(admission),
            folder: folder.map(Path::to_owned),
            owner_is,
            urgency: Arc::downgrade(&urgency.0),
        };
        let over = Arc::clone(&is_over);
        let ear = joined.ear;
        let (ended, has_ended) = mpsc::channel();
        let (kernel, owner) = (session.clone(), joined.link);
        let thread = std::thread::Builder::new()
            .name("door-keeper".to_owned())
            .spawn(move || {
                watcher.watch(ear, &over);
                kernel.disconnect(owner);
                // Остановившего могли уже не ждать.
                let _heard = ended.send(());
            })?;
        Ok(Self {
            session: session.clone(),
            owner: joined.link,
            known,
            is_over,
            waker,
            has_ended,
            thread: Some(thread),
        })
    }

    /// Сторож пересчитывает, когда смотреть на список: взяли нового держателя [`Hurry`].
    pub fn wake(&self) {
        self.waker.wake();
    }

    pub fn deed(&self, connector: &ConnectorId) -> Option<Deed> {
        lock(&self.known).deeds.get(connector).cloned()
    }

    /// Клиенты, которые приходили через этот коннектор, и ушедшие тоже.
    pub fn people(&self, connector: &ConnectorId) -> Vec<ClientId> {
        let known = lock(&self.known);
        let people = known.clients.iter();
        let people = people.filter(|(_, own)| *own == connector);
        people.map(|(client, _)| *client).collect()
    }

    /// Когда коннекторы подключались с тех пор, как дверь открыли.
    pub fn seen(&self) -> BTreeMap<ConnectorId, SystemTime> {
        lock(&self.known).seen.clone()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        self.waker.wake();
        // Сторож читает файл списка, а останавливает его поток окна: с замолчавшего диска его не дожидаются, уйдёт сам.
        match self.has_ended.recv_timeout(ENDS_WITHIN) {
            Ok(()) => {
                if let Some(thread) = self.thread.take()
                    && thread.join().is_err()
                {
                    eprintln!("Сторож двери упал раньше, чем его остановили");
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                eprintln!("Сторож двери упал раньше, чем его остановили");
                self.session.disconnect(self.owner);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn lock(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Watcher {
    session: Session,
    owner: Link,
    known: Arc<Mutex<Known>>,
    admission: Arc<Admission>,
    /// Где лежит список коннекторов.
    folder: Option<PathBuf>,
    owner_is: OwnerIs,
    /// Сколько держателей [`Hurry`] сверх самой двери.
    urgency: Weak<()>,
}

impl Watcher {
    fn watch(&self, mut ear: Ear, is_over: &AtomicBool) {
        let is_list_touched = Arc::<AtomicBool>::default();
        let mut news = DiskNews::start({
            let (waker, is_list_touched) = (ear.waker(), Arc::clone(&is_list_touched));
            move || {
                is_list_touched.store(true, Ordering::Release);
                waker.wake();
            }
        });
        let mut look_at = Instant::now();
        let mut looked_at = look_at;
        while !is_over.load(Ordering::Acquire) {
            if let Err(refusal) = self.hear() {
                eprintln!("Новости двери не прочитались: {:?}", refusal.reason);
            }
            let is_touched = is_list_touched.swap(false, Ordering::AcqRel);
            if is_touched || self.due(looked_at, look_at) <= Instant::now() {
                // Сперва слушают, потом читают: отзыв, пришедший между чтением и подпиской, пропал бы.
                let pace = match news.keep(self.list_and_its_folder()).heard {
                    Heard::Everything => LOOKS_IN_SILENCE,
                    Heard::NotAll => LOOKS_AT_THE_LIST,
                };
                if self.admission.refresh() {
                    self.wake_window();
                }
                looked_at = Instant::now();
                look_at = looked_at + pace;
            }
            let due = self.due(looked_at, look_at);
            ear.wait_for_news(due.saturating_duration_since(Instant::now()));
        }
    }

    /// Когда смотреть на список в следующий раз. `planned` — по тому, рассказывает ли о нём система.
    fn due(&self, looked_at: Instant, planned: Instant) -> Instant {
        // Одну ссылку держит сама дверь.
        if self.urgency.strong_count() > 1 {
            planned.min(looked_at + LOOKS_AT_THE_LIST)
        } else {
            planned
        }
    }

    /// Список заменяют переименованием, поэтому слушают папку, а из новостей берут только те, что о нём.
    fn list_and_its_folder(&self) -> Places {
        let mut places = Places::default();
        let list = self.folder.iter().map(|folder| folder.join(FILE_NAME));
        list.for_each(|list| places.add_file(&list));
        places
    }

    fn wake_window(&self) {
        if let OwnerIs::AtTheWindow(wake) = &self.owner_is {
            wake();
        }
    }

    /// Вычитывает всё, что накопилось.
    fn hear(&self) -> Result<(), protocol::Refusal> {
        loop {
            let batch = self.session.read_events(self.owner, NEWS_AT_ONCE)?;
            // После разрыва кто здесь, спрашивают заново; пропущенные дела показывать уже поздно.
            if batch.gap.is_some() {
                self.learn_who_is_here(None);
            }
            let has_changed = batch.events.iter().filter(|event| self.take(event)).count() > 0;
            if has_changed || batch.gap.is_some() {
                self.wake_window();
            }
            if !batch.has_more {
                return Ok(());
            }
        }
    }

    /// Отвечает, есть ли окну что показать нового.
    fn take(&self, event: &Event) -> bool {
        let what = match &event.body {
            EventBody::ClientJoined { .. } => {
                self.learn_who_is_here(event.client);
                return true;
            }
            EventBody::Asked { question } => {
                if matches!(self.owner_is, OwnerIs::Away) {
                    let refused = self.session.answer(self.owner, question.id, Answer::No);
                    // Вопрос мог закрыться сам.
                    drop(refused);
                }
                return true;
            }
            EventBody::ClientLeft | EventBody::Refused { .. } => return true,
            EventBody::Edited {
                label,
                touched,
                revision,
                ..
            } => What::Edited {
                label: label.clone(),
                objects: touched.len(),
                revision: *revision,
            },
            EventBody::Undone {
                touched, revision, ..
            } => What::SteppedBack {
                objects: touched.len(),
                revision: *revision,
            },
            EventBody::Acted { action, shelf, .. } => What::Acted {
                action: action.clone(),
                shelf: *shelf,
            },
            _ => return false,
        };
        self.note(event.client, what)
    }

    /// Дело владельца и самого ядра здесь ни при чём.
    fn note(&self, client: Option<ClientId>, what: What) -> bool {
        let mut known = lock(&self.known);
        let by = client.and_then(|client| Some((client, known.clients.get(&client)?.clone())));
        let Some((client, connector)) = by else {
            return false;
        };
        let deed = Deed {
            client,
            what,
            at: SystemTime::now(),
        };
        known.deeds.insert(connector, deed);
        true
    }

    /// `joined` — о чьём приходе только что услышали; `None` — новости прослушали, и кто приходил, неизвестно. Он мог успеть и уйти:
    /// ядро ушедших помнит, и работа его остаётся подписанной.
    fn learn_who_is_here(&self, joined: Option<ClientId>) {
        let answer = self
            .session
            .handle(self.owner, RequestId(0), Request::Situation);
        let ServerMessage::Situation { situation, .. } = answer else {
            return;
        };
        let mut known = lock(&self.known);
        for participant in situation.participants {
            let Some(connector) = participant.connector else {
                continue;
            };
            if participant.is_here || joined == Some(participant.id) {
                known.seen.insert(connector.clone(), SystemTime::now());
            }
            known.clients.insert(participant.id, connector);
        }
    }
}
