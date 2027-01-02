//! Кого пускать и что ему можно: список коннекторов, пропуска двери и права в ядре, всегда вместе.
//!
//! Файл списка один на все запущенные редакторы. Поменял его другой — здесь это действует так же, как своя правка: отключённый
//! там перестаёт входить и сюда.
//!
//! Ни файл, ни папки программ поток окна не читает. Файл читает и пишет свой поток хозяина ([`Admission::ask`]), папки —
//! отдельные потоки (`reading.rs`). Окно берёт только готовое ([`Shown`]): под этим замком нет ни диска, ни ожидания, поэтому
//! замолчавшая сетевая папка не запирает ни кадр, ни «Turn off».
use super::{
    DoorAction, DoorAnswer,
    connectors::{Connector, Connectors, ConnectorsError, Listing},
    errand::perform,
    meet::meet,
    reading::{self, Answers, CardRights},
    roles::{self, Role},
};
use channel::Door;
use kernel::{Charter, Files, Host, Rights};
use protocol::ConnectorId;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// Сколько ждать ответа папок, прежде чем считать их замолчавшими. Не настройка: исправный диск отвечает за миллисекунды, а
/// опоздавший ответ ничего не портит — права встают сами, как только он придёт.
const FOLDERS_ANSWER_WITHIN: Duration = Duration::from_millis(250);

/// Сколько тот, кто стучится, ждёт, пока поток хозяина разберёт начатое. Не настройка: столько же ждут чужой записи файла.
const KEEPER_ANSWERS_WITHIN: Duration = Duration::from_secs(3);

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Дело потока хозяина.
type Errand = Box<dyn FnOnce(&Arc<Admission>) + Send>;

/// Чем кончилась просьба о списке.
pub(super) type Done = Receiver<Result<DoorAnswer, ConnectorsError>>;

pub(super) struct Admission {
    host: Host,
    door: Door,
    /// Диск, на котором смотрят папки программ.
    files: Arc<dyn Files>,
    /// Список вместе с файлом: под этим замком читают и пишут `connectors.json` и ждут другой редактор. Берут раньше `shown`,
    /// наоборот — никогда. Поток окна его не берёт.
    record: Mutex<Connectors>,
    shown: Mutex<Shown>,
    /// Прочитали чьи-то папки.
    has_read: Condvar,
    /// Кого будить, когда что-то стало готово без участия окна.
    wake: Mutex<Option<Wake>>,
    errands: Sender<Errand>,
}

/// То, что уже действует: список, права по нему и всё, что о них знают без диска.
#[derive(Default)]
struct Shown {
    list: Listing,
    revision: u64,
    problem: Option<String>,
    /// Что ядро знает о коннекторе: по какой записи даны права. `None` — «нельзя ничего», папки не ответили вовремя. Пускают
    /// только тех, о ком ядро уже знает.
    told: BTreeMap<ConnectorId, Option<Charter>>,
    /// Права по записи из списка, с последними ответами дисков. Есть у каждого прочитанного, и у выключенного.
    read: BTreeMap<ConnectorId, (Charter, CardRights)>,
    /// Чьи права ждут ответа папок.
    reading: BTreeMap<ConnectorId, Reading>,
    /// Что диски ответили о папках в последний раз.
    known: BTreeMap<String, Answers>,
    /// О каких папках спрашивают сейчас и с какого мига. Об одной папке спрашивает один поток: замолчавшая не копит их.
    asking: BTreeMap<String, Instant>,
    /// Просьбы окна, ещё не легшие в файл, и те, что не записались: отнятое ими уже отнято.
    ahead: Vec<Ahead>,
    /// Свои записи: номер списка до и после. Ими просьба, сделанная по номеру до них, узнаёт, что список менял только окно.
    own_steps: BTreeMap<u64, u64>,
    last_ticket: u64,
    /// Список поменялся, а окну об этом ещё не сказали.
    is_unshown: bool,
    /// Файл списка уже прочитан.
    is_read: bool,
}

struct Reading {
    charter: Charter,
    /// Папки, ответа о которых ещё нет.
    awaited: BTreeSet<String>,
    due: Instant,
    /// Срок прошёл: программе пока нельзя ничего.
    is_late: bool,
}

struct Ahead {
    ticket: u64,
    action: DoorAction,
    holds: BTreeMap<ConnectorId, Hold>,
    /// Не записалось: отнятое остаётся отнятым до конца запуска.
    is_failed: bool,
}

/// Чем просьба держит программу, пока не легла в файл.
struct Hold {
    /// Какой запись станет. `None` — программу отключают или убирают.
    charter: Option<Charter>,
    /// Прежний секрет меняют: по нему больше не пускают.
    is_passless: bool,
}

impl Admission {
    /// `folder` — где лежит список; `None` — хранить негде. Возвращается сразу: список читает поток хозяина, и это первое его
    /// дело.
    pub fn new(host: Host, door: Door, folder: Option<&Path>, files: Arc<dyn Files>) -> Arc<Self> {
        let (errands, asked) = mpsc::channel();
        let admission = Arc::new(Self {
            host,
            door,
            files,
            record: Mutex::default(),
            shown: Mutex::default(),
            has_read: Condvar::new(),
            wake: Mutex::default(),
            errands,
        });
        // Без потока хозяина списка не будет: пускать никого нельзя, и человеку это сказано.
        if let Err(error) = start_keeper(Arc::downgrade(&admission), asked) {
            let why = format!("The list of connected programs cannot be read: {error}");
            admission.shown().problem = Some(why);
        }
        let folder = folder.map(Path::to_owned);
        admission.send(move |admission| {
            {
                let mut record = admission.record();
                *record = Connectors::load(folder.as_deref());
                admission.publish(&record, None);
                admission.shown().is_read = true;
            }
            admission.settle();
            admission.wake_window();
        });
        // Дверь живёт внутри допуска, поэтому обратно он держится слабо.
        let known = Arc::downgrade(&admission);
        admission.door.renew_passes_by(move || {
            if let Some(admission) = known.upgrade() {
                admission.renew();
            }
        });
        admission
    }

    pub fn is_read(&self) -> bool {
        self.shown().is_read
    }

    fn record(&self) -> MutexGuard<'_, Connectors> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Сделано ли всё, о чём просили, и пришли ли ответы дисков, которых ещё ждут. Молчащие папки в счёт не идут.
    #[cfg(test)]
    pub fn is_at_rest(&self) -> bool {
        self.catch_up(KEEPER_ANSWERS_WITHIN);
        let shown = self.shown();
        let is_read = shown.is_read;
        let is_reading = shown.reading.values().any(|reading| !reading.is_late);
        is_read && !is_reading && shown.ahead.iter().all(|ahead| ahead.is_failed)
    }

    pub fn wake_by(&self, wake: Wake) {
        *self.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(wake);
    }

    fn wake_window(&self) {
        let wake = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    fn send(&self, errand: impl FnOnce(&Arc<Self>) + Send + 'static) {
        // Поток хозяина уходит только вместе с допуском: отказать некому.
        if self.errands.send(Box::new(errand)).is_err() {
            eprintln!("Поток списка коннекторов не отвечает: просьба не исполнена");
        }
    }

    /// Ждёт, пока поток хозяина разберёт всё, что ему уже дали, но не дольше `within`. Окно так не ждёт.
    pub fn catch_up(&self, within: Duration) {
        let (done, reached) = mpsc::channel();
        self.send(move |_| {
            // Не дождались — слушать уже некому.
            let _heard = done.send(());
        });
        match reached.recv_timeout(within) {
            // Дошли, или диск молчит дольше, чем ждут: тогда решает то, что уже в памяти.
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                eprintln!("Поток списка коннекторов кончился раньше ответа");
            }
        }
    }

    /// Просьба о списке. Отнятое ею действует сразу, здесь же и без диска; файл пишет поток хозяина, и добавленное встаёт
    /// после записи и чтения папок. `seen` — какой список видел просящий: сменили его с тех пор не он — правка не проходит,
    /// иначе старый снимок вернул бы отозванное. Итог приходит в ответ.
    pub fn ask(&self, action: DoorAction, seen: Option<u64>) -> Done {
        let (reply, done) = mpsc::channel();
        let ticket = self.shown().hold(&self.host, &self.door, &action);
        // Отключить и убрать можно и по старому снимку: отнять лишнего этим нельзя.
        let seen =
            seen.filter(|_| !matches!(action, DoorAction::Disconnect(_) | DoorAction::Remove(_)));
        self.send(move |admission| {
            let result = admission.write(seen, ticket, &action);
            admission.settle();
            // Тот, кто спросил, мог уже не ждать.
            let _heard = reply.send(result);
            admission.wake_window();
        });
        done
    }

    /// То, что просьба о списке делает в файле. Зовут из потока хозяина.
    fn write(
        self: &Arc<Self>,
        seen: Option<u64>,
        ticket: u64,
        action: &DoorAction,
    ) -> Result<DoorAnswer, ConnectorsError> {
        let mut record = self.record();
        let seen = seen.map(|seen| self.shown().after_own(seen));
        record.expect(seen);
        let result = perform(&mut record, action);
        record.expect(None);
        if result.is_ok() {
            // Запись поднимает номер ровно на один.
            let after = record.revision();
            let before = after.saturating_sub(1);
            self.shown().own_steps.insert(before, after);
        }
        self.publish(&record, Some((ticket, result.as_ref().err())));
        result
    }

    /// Дописывает, когда кого видели. Не ждут: это не права.
    pub fn remember_seen(&self, seen: BTreeMap<ConnectorId, u64>) {
        self.send(move |admission| {
            let kept = {
                let mut record = admission.record();
                let kept = record.remember_seen(|connector| seen.get(connector).copied());
                if kept.is_ok() {
                    let after = record.revision();
                    let before = after.saturating_sub(1);
                    admission.shown().own_steps.insert(before, after);
                }
                admission.publish(&record, None);
                kept
            };
            admission.settle();
            if let Err(error) = kept {
                eprintln!("Когда подключались чужие программы, не записано: {error}");
            }
        });
    }

    /// Не поменял ли список другой редактор. Отвечает, показывать ли его заново. Читает файл: зовут не из окна.
    pub fn refresh(self: &Arc<Self>) -> bool {
        self.reread();
        std::mem::take(&mut self.shown().is_unshown)
    }

    /// То же, когда список понадобился самой двери: тому, кто стучится, нужен список не старше стука.
    fn renew(self: &Arc<Self>) {
        self.catch_up(KEEPER_ANSWERS_WITHIN);
        self.reread();
    }

    fn reread(self: &Arc<Self>) {
        {
            let mut record = self.record();
            if record.refresh() {
                self.publish(&record, None);
                self.shown().is_unshown = true;
            }
        }
        // И без перемены: список мог только что принести другой поток, а права по нему ещё читают.
        self.settle();
    }

    /// Показывает список, каким он лёг в файл, и заказывает права тем, у кого поменялась запись. `done` — чем кончилась
    /// просьба окна: её держание снимают или оставляют.
    fn publish(
        self: &Arc<Self>,
        record: &Connectors,
        done: Option<(u64, Option<&ConnectorsError>)>,
    ) {
        let mut shown = self.shown();
        shown.list = record.listing().clone();
        shown.revision = record.revision();
        shown.problem = record.problem().map(ToString::to_string);
        if let Some((ticket, error)) = done {
            shown.settle_ahead(ticket, error);
        }
        let charters = shown.list.connectors.iter().map(|connector| {
            let charter = roles::charter(connector, &shown.list.roles);
            (connector.id.clone(), charter)
        });
        let charters: BTreeMap<_, _> = charters.collect();
        shown.read.retain(|id, _| charters.contains_key(id));
        shown
            .reading
            .retain(|id, reading| charters.get(id) == Some(&reading.charter));
        for (id, charter) in charters {
            let is_read = shown.read.get(&id).is_some_and(|(by, _)| *by == charter);
            if is_read || shown.reading.contains_key(&id) {
                continue;
            }
            self.order(&mut shown, id, charter);
        }
        shown.tell(&self.host, &self.door);
    }

    /// Заказывает права по новой записи: о каждой её папке спрашивают заново, а о той, о которой уже спрашивают, ждут того же
    /// ответа.
    fn order(self: &Arc<Self>, shown: &mut Shown, id: ConnectorId, charter: Charter) {
        let mut awaited = reading::folders_of(&charter);
        let now = Instant::now();
        let mut is_late = false;
        awaited.retain(|folder| {
            if let Some(since) = shown.asking.get(folder) {
                // Молчит уже дольше срока — ждать её снова незачем.
                is_late |= since.elapsed() >= FOLDERS_ANSWER_WITHIN;
                return true;
            }
            let is_asked = self.start_asking(folder.clone());
            if is_asked {
                shown.asking.insert(folder.clone(), now);
            } else {
                // Не запустился поток — ответа не будет: папка считается нечитаемой.
                shown.known.insert(folder.clone(), Answers::default());
            }
            is_asked
        });
        if awaited.is_empty() {
            let card = CardRights::from_known(&shown.known, &charter);
            shown.read.insert(id, (charter, card));
            return;
        }
        let reading = Reading {
            charter,
            awaited,
            due: now + FOLDERS_ANSWER_WITHIN,
            is_late,
        };
        shown.reading.insert(id, reading);
    }

    /// Спрашивает диск отдельным потоком: с замолчавшего он не вернётся, и ждать его нечем, кроме срока.
    fn start_asking(self: &Arc<Self>, folder: String) -> bool {
        let (admission, files) = (Arc::downgrade(self), Arc::clone(&self.files));
        let started = std::thread::Builder::new()
            .name("door-folders".to_owned())
            .spawn(move || {
                let answers = reading::ask(files.as_ref(), &folder);
                if let Some(admission) = admission.upgrade() {
                    admission.answered(folder, answers);
                }
            });
        if let Err(error) = &started {
            eprintln!("Папки программы не прочитаны: {error}");
        }
        started.is_ok()
    }

    /// Диск ответил о папке.
    fn answered(&self, folder: String, answers: Answers) {
        let mut was_late = false;
        {
            let mut shown = self.shown();
            shown.asking.remove(&folder);
            shown.known.insert(folder.clone(), answers);
            for reading in shown.reading.values_mut() {
                reading.awaited.remove(&folder);
            }
            let ready = shown.reading.iter();
            let ready = ready.filter(|(_, reading)| reading.awaited.is_empty());
            let ready: Vec<_> = ready.map(|(id, _)| id.clone()).collect();
            for id in ready {
                if let Some(reading) = shown.reading.remove(&id) {
                    was_late |= reading.is_late;
                    let card = CardRights::from_known(&shown.known, &reading.charter);
                    shown.read.insert(id, (reading.charter, card));
                }
            }
            shown.tell(&self.host, &self.door);
        }
        self.has_read.notify_all();
        // Вовремя прочитанное покажет тот, кто ждал.
        if was_late {
            self.wake_window();
        }
    }

    /// Ждёт заказанных чтений, каждого — не дольше его срока. Не дождались — программе нельзя ничего, пока папки не ответят:
    /// прежние права могли быть шире новых. Окно так не ждёт.
    fn settle(&self) {
        // Чтения, заказанные другими уже после этого мига, ждут они сами.
        let limit = Instant::now() + FOLDERS_ANSWER_WITHIN;
        let mut has_late = false;
        let mut shown = self.shown();
        loop {
            let now = Instant::now();
            let mut is_newly_late = false;
            let overdue = shown.reading.values_mut();
            for reading in overdue.filter(|reading| !reading.is_late && reading.due <= now) {
                reading.is_late = true;
                is_newly_late = true;
            }
            if is_newly_late {
                shown.tell(&self.host, &self.door);
                has_late = true;
            }
            let awaited = shown.reading.values();
            let awaited = awaited.filter(|reading| !reading.is_late && reading.due <= limit);
            let Some(next) = awaited.map(|reading| reading.due).min() else {
                break;
            };
            let waited = self
                .has_read
                .wait_timeout(shown, next.saturating_duration_since(now));
            shown = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        drop(shown);
        if has_late {
            self.wake_window();
        }
    }

    /// Список, каким он действует: отключённое просьбой, ещё не легшей в файл, уже отключено.
    pub fn list(&self) -> Vec<Connector> {
        let shown = self.shown();
        let connectors = shown.list.connectors.iter().cloned();
        connectors
            .map(|mut connector| {
                connector.is_on &= !shown.is_held_off(&connector.id);
                connector
            })
            .collect()
    }

    /// Права коннектора, какими они действуют. Диск здесь не читают: окно берёт это каждый кадр.
    pub fn rights(&self, id: &ConnectorId) -> CardRights {
        let shown = self.shown();
        if let Some(charter) = shown.narrowed(id) {
            return CardRights::from_known(&shown.known, &charter);
        }
        match shown.reading.get(id) {
            Some(reading) if reading.is_late => {
                CardRights::unanswered(&reading.charter, &reading.awaited)
            }
            // Пока идёт срок, показывают прочитанное прежде: ядро тоже живёт по нему.
            _ => {
                let read = shown.read.get(id);
                read.map(|(_, card)| card.clone()).unwrap_or_default()
            }
        }
    }

    pub fn roles(&self) -> Vec<Role> {
        self.shown().list.roles.clone()
    }

    /// Номер того списка, что сейчас действует.
    pub fn revision(&self) -> u64 {
        self.shown().revision
    }

    pub fn problem(&self) -> Option<String> {
        self.shown().problem.clone()
    }
}

/// Поток хозяина списка: исполняет дела по очереди, пока допуск жив.
fn start_keeper(admission: Weak<Admission>, asked: Receiver<Errand>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("door-list".to_owned())
        .spawn(move || {
            for errand in asked {
                let Some(admission) = admission.upgrade() else {
                    break;
                };
                errand(&admission);
            }
        })?;
    Ok(())
}

impl Shown {
    /// Номер, каким стал бы `seen` после своих записей.
    fn after_own(&self, mut seen: u64) -> u64 {
        while let Some(next) = self.own_steps.get(&seen).filter(|next| **next > seen) {
            seen = *next;
        }
        seen
    }

    /// Применяет просьбу к копии списка в памяти — тем же кодом, что и к файлу, — и сразу держит всех, у кого она отнимает.
    fn hold(&mut self, host: &Host, door: &Door, action: &DoorAction) -> u64 {
        self.last_ticket += 1;
        let ticket = self.last_ticket;
        let mut copy = Connectors::over(self.list.clone());
        for ahead in self.ahead.iter().filter(|ahead| !ahead.is_failed) {
            // Не прошедшая на копии не пройдёт и в файле: держать за неё некого.
            let _tried = perform(&mut copy, &ahead.action);
        }
        let before = copy.listing().clone();
        let mut holds = BTreeMap::new();
        if perform(&mut copy, action).is_ok() {
            let after = copy.listing();
            for former in &before.connectors {
                let now = after.connectors.iter().find(|one| one.id == former.id);
                let was = roles::charter(former, &before.roles);
                let charter = now
                    .filter(|now| now.is_on)
                    .map(|now| roles::charter(now, &after.roles));
                let is_passless = now.is_some_and(|now| !now.has_the_secret_of(former));
                if charter.as_ref() != Some(&was) || is_passless {
                    let hold = Hold {
                        charter,
                        is_passless,
                    };
                    holds.insert(former.id.clone(), hold);
                }
            }
        }
        let ahead = Ahead {
            ticket,
            action: action.clone(),
            holds,
            is_failed: false,
        };
        self.ahead.push(ahead);
        self.tell(host, door);
        ticket
    }

    /// Просьба дошла до файла. Записалась — держать за неё больше некого. Не записалась из-за самого файла — отнятое ею
    /// остаётся отнятым до конца запуска: позже записанное о другом его не вернёт. Снимает это только прямое «впустить снова».
    fn settle_ahead(&mut self, ticket: u64, error: Option<&ConnectorsError>) {
        let Some(at) = self.ahead.iter().position(|ahead| ahead.ticket == ticket) else {
            return;
        };
        match error {
            Some(ConnectorsError::NotWritten { .. } | ConnectorsError::Unreadable { .. }) => {
                self.ahead[at].is_failed = true;
            }
            Some(_) => {
                self.ahead.remove(at);
            }
            None => {
                let written = self.ahead.remove(at);
                let DoorAction::LetIn(let_in) = written.action else {
                    return;
                };
                for former in self.ahead.iter_mut().filter(|ahead| ahead.is_failed) {
                    former
                        .holds
                        .retain(|id, hold| *id != let_in || hold.charter.is_some());
                }
                self.ahead
                    .retain(|ahead| !ahead.is_failed || !ahead.holds.is_empty());
            }
        }
    }

    fn holds_of<'a>(&'a self, id: &'a ConnectorId) -> impl Iterator<Item = &'a Hold> {
        self.ahead
            .iter()
            .filter_map(move |ahead| ahead.holds.get(id))
    }

    fn is_held_off(&self, id: &ConnectorId) -> bool {
        self.holds_of(id).any(|hold| hold.charter.is_none())
    }

    /// Запись, по которой программа живёт, пока просьбы о ней не легли в файл. `None` — они ничего у неё не отнимают.
    fn narrowed(&self, id: &ConnectorId) -> Option<Charter> {
        let connector = self.list.connectors.iter().find(|one| one.id == *id)?;
        let written = roles::charter(connector, &self.list.roles);
        let written = meet(&written, &written);
        let narrowed = self
            .holds_of(id)
            .filter_map(|hold| hold.charter.as_ref())
            .fold(written.clone(), |narrow, held| meet(&narrow, held));
        (narrowed != written).then_some(narrowed)
    }

    /// Приводит ядро и дверь к списку и к тому, что о папках уже известно. С теми, кого по нему не пустили бы, связь рвётся
    /// здесь же.
    fn tell(&mut self, host: &Host, door: &Door) {
        let is_on = |id: &ConnectorId| {
            let mut list = self.list.connectors.iter();
            list.any(|one| one.is_on && one.id == *id) && !self.is_held_off(id)
        };
        // У выключенных и убранных прав нет и в ядре: то, что держалось на прежних, кончается.
        let gone: Vec<_> = self.told.keys().filter(|id| !is_on(id)).cloned().collect();
        for id in gone {
            self.told.remove(&id);
            host.set_rights(&id, Rights::default());
        }
        let connectors = self.list.connectors.iter();
        let on = connectors.filter(|one| one.is_on && !self.is_held_off(&one.id));
        let on: Vec<_> = on.map(|one| one.id.clone()).collect();
        for id in &on {
            let (by, rights) = if let Some(narrowed) = self.narrowed(id) {
                // Отнятое действует сразу, по запомненным ответам дисков.
                let card = CardRights::from_known(&self.known, &narrowed);
                (Some(narrowed), card.rights)
            } else {
                match self.reading.get(id) {
                    // Срок ещё идёт: действует прежнее, а новый в двери пока не появляется.
                    Some(reading) if !reading.is_late => continue,
                    Some(_) => (None, Rights::default()),
                    None => {
                        let Some((by, card)) = self.read.get(id) else {
                            continue;
                        };
                        (Some(by.clone()), card.rights.clone())
                    }
                }
            };
            if self.told.get(id) != Some(&by) {
                host.set_rights(id, rights);
                self.told.insert(id.clone(), by);
            }
        }
        let known = self.list.connectors.iter().filter(|one| {
            let mut holds = self.holds_of(&one.id);
            self.told.contains_key(&one.id) && !holds.any(|hold| hold.is_passless)
        });
        door.set_passes(known.filter_map(Connector::pass).collect());
    }
}
