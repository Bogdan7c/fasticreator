//! Единственный хозяин настроек. Окно, служба и чужие программы читают и меняют их здесь одной дорогой:
//! окно — [`SettingsHome::change_as_owner`], остальные — через [`SettingsPort`](super::SettingsPort).
//!
//! Меняют настройки копией: новые прижимают к пределам, сличают с прежними и ставят на место целиком, поэтому негодного или
//! половинчатого в них не бывает. Всё, что из перемены следует, — запись в файл, рассказ клиентам, звонок окну — делает свой
//! поток ([`keeper`]), и рука на ползунке его не ждёт.
//!
//! Память окна здесь только проходит насквозь: файл у неё с настройками общий, а хозяин свой.
mod keeper;
mod last_write;
mod news;
#[cfg(test)]
mod tests;

pub use keeper::SettingsKeeper;

use super::{
    WindowMemory, WorkspaceError, WorkspaceSettings, WorkspaceStore,
    patch::{Change, Changes, changes_between},
    registry::{self, Key, Setting},
    store::{Contents, Loaded},
};
use crate::{
    config::BackgroundProgressConfig,
    disk_news::{Found, LookPace, Looks},
    preferences::{
        described::Audience,
        tree::{at, put, settings_of, tree_of},
    },
};
use document::file_stamp::FileStamp;
use kernel::{Cause, Host, WeakHost};
use news::News;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

/// В каком темпе следуют за настройками.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// Сколько ждать следующей перемены, прежде чем писать файл: ползунок под рукой не должен писать его на каждый шаг.
    pub written_after: Duration,
    /// Дольше этого перемена файла не ждёт, даже если за ней всё время идут новые: рука остановится, а программа может и не
    /// остановиться.
    pub written_within: Duration,
    /// Как часто смотреть, не записал ли файл кто-то другой. Чужая правка видна через два взгляда.
    pub looks: LookPace,
    /// Сколько копить следующие перемены, прежде чем рассказать о них клиентам: ползунок меняет настройку сотни раз.
    pub news_every: Duration,
}

impl From<&BackgroundProgressConfig> for Pace {
    fn from(config: &BackgroundProgressConfig) -> Self {
        Self {
            written_after: config.settings_write_delay,
            written_within: config.settings_write_deadline,
            looks: LookPace {
                settling: config.settings_check_interval,
                quiet: config.quiet_check_interval,
            },
            news_every: config.settings_news_interval,
        }
    }
}

/// Файл не записался: через сколько пробовать снова. Не настройка: человеку о беде уже сказали, а повтор бесплатен.
const TRIES_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// Копия стоит указателя.
#[derive(Clone)]
pub struct SettingsHome(Arc<Shared>);

struct Shared {
    store: WorkspaceStore,
    pace: Pace,
    known: Mutex<Known>,
    /// Будит сторожа.
    bell: Condvar,
    /// К файлу подходят по одному: сторож и окно, которое закрывают, могли бы взяться за него разом. Прочитанное до чужой записи и
    /// принятое после неё отменило бы её в памяти.
    at_the_file: Mutex<()>,
    /// Рассказывают тоже по одному: вторая новость не должна обогнать первую.
    telling: Mutex<()>,
    /// Кому рассказывать. Сессия появляется позже настроек, с которыми её заводят.
    host: OnceLock<WeakHost>,
    /// Кто живёт по этим настройкам: окно или служба.
    follower: OnceLock<Follower>,
}

type Follower = Box<dyn Fn(&SettingsHome) + Send + Sync>;

struct Known {
    settings: Arc<WorkspaceSettings>,
    memory: WindowMemory,
    /// Растёт с каждой переменой того, что видно снаружи. О закрытом она не говорит ничего.
    version: u64,
    /// Когда каждую настройку меняли в последний раз.
    changed_at: BTreeMap<&'static str, u64>,
    /// Чего в файле ещё нет.
    unwritten: Changes,
    write_at: Option<Instant>,
    /// С какого мига ждёт самая старая из этих перемен.
    waits_since: Option<Instant>,
    /// Когда смотреть на файл снова.
    looks: Looks,
    /// Каким файл видели, когда читали или писали его в последний раз.
    seen: Option<FileStamp>,
    /// Каким он был при прошлом взгляде, если с тех пор его ещё не читали.
    glimpsed: Option<FileStamp>,
    /// Что в нём тогда стояло.
    in_file: Value,
    news: News,
    /// Перемена или беда, о которой ещё не знает тот, кто по настройкам живёт.
    is_fresh: bool,
    complaint: Complaint,
    /// Программа заканчивает: перемен от чужих больше не принимают.
    is_ending: bool,
    is_over: bool,
}

/// Беда с файлом и рассказали ли о ней человеку.
#[derive(Default)]
struct Complaint {
    about: Option<WorkspaceError>,
    is_told: bool,
}

impl Complaint {
    /// Об одной и той же беде говорят один раз. Отвечает, есть ли что рассказать нового.
    fn note(&mut self, about: Option<WorkspaceError>) -> bool {
        let is_other = self.about != about;
        if is_other {
            self.is_told = about.is_none();
            self.about = about;
        }
        is_other && !self.is_told
    }
}

/// Чем просьба кончилась.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub version: u64,
    /// Что стало другим, именами. Закрытого здесь нет.
    pub names: Vec<&'static str>,
    /// Почему перемена пока живёт только в памяти.
    pub trouble: Option<WorkspaceError>,
}

/// Почему просьбу не исполнили.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSet {
    /// Кто-то менял названное после версии, которую видел просящий.
    MovedOn {
        version: u64,
        names: Vec<&'static str>,
    },
    /// Программа заканчивает, и записать это было бы уже некому.
    Ending,
}

/// Чего просят у названных настроек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wanted {
    /// Принять эти значения.
    Values,
    /// Вернуться к исходным и забыть, что стояло в файле.
    Reset,
}

/// Настройки одной версии.
#[derive(Debug, Clone)]
pub struct Seen {
    pub settings: Arc<WorkspaceSettings>,
    pub version: u64,
    pub trouble: Option<WorkspaceError>,
}

/// Откуда перемена взялась.
enum Origin {
    /// Попросили здесь: её надо записать.
    Here,
    /// Прочитана из файла: там она уже есть.
    File,
}

impl SettingsHome {
    /// Читает файл. Не вышло — работа идёт на исходных значениях, а причину скажет [`take_complaint`](Self::take_complaint).
    pub fn load(store: WorkspaceStore, pace: Pace) -> Self {
        let Loaded {
            contents:
                Contents {
                    settings,
                    memory,
                    written,
                    ..
                },
            trouble,
            stamp,
        } = store.load();
        let mut complaint = Complaint::default();
        complaint.note(trouble);
        let known = Known {
            settings: Arc::new(settings),
            memory,
            version: 1,
            changed_at: BTreeMap::new(),
            unwritten: Changes::new(),
            write_at: None,
            waits_since: None,
            looks: Looks::new(pace.looks),
            seen: stamp,
            glimpsed: None,
            in_file: written,
            news: News::default(),
            is_fresh: false,
            complaint,
            is_ending: false,
            is_over: false,
        };
        Self(Arc::new(Shared {
            store,
            pace,
            known: Mutex::new(known),
            bell: Condvar::new(),
            at_the_file: Mutex::default(),
            telling: Mutex::default(),
            host: OnceLock::new(),
            follower: OnceLock::new(),
        }))
    }

    /// Настройки без файла: проверка не должна трогать настроек человека.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        let pace = &BackgroundProgressConfig::default();
        Self::load(WorkspaceStore::in_memory(), pace.into())
    }

    /// Настройки из файла проверки.
    #[cfg(test)]
    pub fn at(path: PathBuf) -> Self {
        let pace = &BackgroundProgressConfig::default();
        Self::load(WorkspaceStore::at(path), pace.into())
    }

    /// Папка файла настроек: рядом лежат и другие файлы рабочего места.
    pub fn folder(&self) -> Option<PathBuf> {
        self.0.store.folder()
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        // Под замком только переставляют готовое: упавший поток оставил после себя целое.
        self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Сессия родилась: с этого мига о переменах рассказывают её клиентам.
    pub fn serve(&self, host: &Host) {
        // Второй сессии у настроек не бывает.
        let _ = self.0.host.set(host.weak());
    }

    /// Сессия, которой рассказывают. `None` — её ещё нет или уже закрыли.
    pub(super) fn host(&self) -> Option<Host> {
        self.0.host.get().and_then(WeakHost::upgrade)
    }

    /// `follower` зовут из потока сторожа после каждой перемены, чьей бы она ни была, и когда с файлом вышла беда. Держать у себя
    /// хозяина настроек он не должен: тот держит его самого.
    pub fn followed_by(&self, follower: impl Fn(&Self) + Send + Sync + 'static) {
        let _ = self.0.follower.set(Box::new(follower));
    }

    pub fn now(&self) -> Arc<WorkspaceSettings> {
        self.known().settings.clone()
    }

    pub fn seen(&self) -> Seen {
        let known = self.known();
        Seen {
            settings: known.settings.clone(),
            version: known.version,
            trouble: known.trouble(),
        }
    }

    /// Каким окно оставили в прошлый раз.
    pub fn memory(&self) -> WindowMemory {
        self.known().memory.clone()
    }

    /// Беда с файлом, о которой человек ещё не слышал.
    pub fn take_complaint(&self) -> Option<WorkspaceError> {
        let mut known = self.known();
        let complaint = &mut known.complaint;
        let is_new = !std::mem::replace(&mut complaint.is_told, true);
        complaint.about.clone().filter(|_| is_new)
    }

    /// Меняет настройки от имени владельца: ему открыто всё. Нелепые числа встают на край.
    ///
    /// `seen` — настройки, на которые человек смотрел. Меняется только то, что он тронул: страница настроек отдаёт раздел целиком,
    /// а соседнее поле в нём за это время могла сменить чужая программа.
    pub fn change_as_owner(
        &self,
        cause: Cause,
        seen: &WorkspaceSettings,
        edit: impl FnOnce(&mut WorkspaceSettings),
    ) -> Changed {
        let mut wanted = seen.clone();
        edit(&mut wanted);
        let (seen, wanted) = (tree_of(seen), held(&tree_of(&wanted)));
        let mut known = self.known();
        let mut now = tree_of(&*known.settings);
        for setting in registry::settings() {
            let value = setting.value_in(&wanted);
            // «Не число» полю не подходит: такое просто не принимают, а соседние перемены остаются.
            if value != setting.value_in(&seen) && setting.field.accepts(value) {
                put(&mut now, &setting.key.0, value.clone());
            }
        }
        self.settle(&mut known, now, cause, Origin::Here)
    }

    /// Возвращает обычные значения от имени владельца: ему открыто и то, что от чужих программ закрыто.
    pub fn reset_as_owner(&self, cause: Cause, settings: &[&'static Setting]) {
        let usual = settings.iter().map(|own| (*own, own.usual().clone()));
        let usual: Vec<_> = usual.collect();
        // Отказать могут одному: программа уже заканчивает, и последние настройки записаны без этого.
        if let Err(refused) = self.set(cause, None, Wanted::Reset, &usual) {
            eprintln!("Настройки не вернулись к обычным: {refused:?}");
        }
    }

    /// Ставит названные значения разом. Проверил их и права на них тот, кто просит: здесь смотрят только, не менял ли названного
    /// кто-то после версии `expected`.
    pub(super) fn set(
        &self,
        cause: Cause,
        expected: Option<u64>,
        wanted: Wanted,
        values: &[(&'static Setting, Value)],
    ) -> Result<Changed, NotSet> {
        let mut known = self.known();
        if known.is_ending {
            return Err(NotSet::Ending);
        }
        // Версии, которой ещё не было, верить нельзя: её запомнили в прошлый запуск, а счёт с тех пор начат заново.
        let expected = expected.map(|seen| if seen > known.version { 0 } else { seen });
        let is_moved = |name: &&str| {
            let changed_at = known.changed_at.get(name).copied().unwrap_or(1);
            expected.is_some_and(|expected| changed_at > expected)
        };
        let names = values.iter().map(|(setting, _)| setting.name.as_str());
        let names: Vec<_> = names.filter(is_moved).collect();
        if !names.is_empty() {
            return Err(NotSet::MovedOn {
                version: known.version,
                names,
            });
        }
        let mut tree = tree_of(&*known.settings);
        for (setting, value) in values {
            put(&mut tree, &setting.key.0, value.clone());
        }
        let changed = self.settle(&mut known, tree, cause, Origin::Here);
        if wanted == Wanted::Reset {
            // Сброс — и о ключе, который держал в файле исходное значение: человек просит забыть сам выбор. А о ключе, которого в файле
            // нет, забывать нечего: появится он там — значит, его выбрал кто-то другой.
            let keys = values.iter().map(|(setting, usual)| (&setting.key, usual));
            let stands = |key: &Key| at(&known.in_file, &key.0).is_some();
            let forgotten: Changes = keys
                .filter(|(key, _)| stands(key) || known.unwritten.contains_key(key))
                .map(|(key, usual)| (key.clone(), Change::forgotten(usual)))
                .collect();
            if !forgotten.is_empty() {
                known.owe(forgotten, self.0.pace);
                self.0.bell.notify_all();
            }
        }
        Ok(changed)
    }

    /// Ставит на место новые настройки и записывает всё, что из этого следует. Не изменилось ничего — не делает ничего.
    fn settle(&self, known: &mut Known, wanted: Value, cause: Cause, origin: Origin) -> Changed {
        // Каждое значение уже примерили к его полю. Обратно в дерево их складывают ради одной записи: 5 и 5.0 — то же число.
        let Some(settings) = settings_of::<WorkspaceSettings>(&wanted) else {
            return known.answer(Vec::new());
        };
        let now = tree_of(&settings);
        let before = tree_of(&*known.settings);
        let all = registry::settings();
        let is_changed = |own: &&Setting| own.value_in(&before) != own.value_in(&now);
        let changed: Vec<_> = all.iter().filter(is_changed).collect();
        if changed.is_empty() {
            return known.answer(Vec::new());
        }
        known.settings = Arc::new(settings);
        known.is_fresh = true;
        if let Origin::Here = origin {
            let changes = changes_between(all, (&before, &now), registry::usual());
            known.owe(changes, self.0.pace);
        }
        let is_told = |own: &&&Setting| {
            matches!(
                own.field.how.audience,
                Audience::Choice | Audience::Place(_)
            )
        };
        let names: Vec<_> = changed
            .iter()
            .filter(is_told)
            .map(|own| own.name.as_str())
            .collect();
        if !names.is_empty() {
            known.version += 1;
            let version = known.version;
            known
                .changed_at
                .extend(names.iter().map(|name| (*name, version)));
            known.news.add(&names, version, cause);
        }
        self.0.bell.notify_all();
        known.answer(names)
    }

    /// Окно запомнило о себе новое. Чужим об этом не говорят.
    pub(super) fn remember(&self, memory: &WindowMemory) {
        let mut known = self.known();
        let [before, now, usual] = [&known.memory, memory, &WindowMemory::default()].map(tree_of);
        let changes = changes_between(registry::memory(), (&before, &now), &usual);
        if changes.is_empty() {
            return;
        }
        known.memory = memory.clone();
        known.owe(changes, self.0.pace);
        self.0.bell.notify_all();
    }

    fn turn_at_the_file(&self) -> MutexGuard<'_, ()> {
        // Замок ничего не охраняет, кроме очереди: упавший перед нами ничего не испортил.
        let turn = self.0.at_the_file.lock();
        turn.unwrap_or_else(PoisonError::into_inner)
    }

    /// Рассказывает клиентам накопленное, не дожидаясь срока.
    fn tell(&self) {
        // Очередь ничего не хранит: упавший перед нами ничего не испортил.
        let turn = self.0.telling.lock();
        let _turn = turn.unwrap_or_else(PoisonError::into_inner);
        let news = {
            let mut known = self.known();
            if known.news.is_empty() {
                return;
            }
            known.news.take(Instant::now())
        };
        if let Some(host) = self.host() {
            host.publish(kernel::News::new(news.0, news.1));
        }
    }

    /// Пишет в файл всё, чего там ещё нет, не дожидаясь срока. Нечего писать — диска не касается. Не вышло — перемены остаются
    /// ждать, а беду видно и всем остальным.
    pub fn write_now(&self) -> Result<(), WorkspaceError> {
        let _turn = self.turn_at_the_file();
        let (changes, seen, settings, memory) = {
            let mut known = self.known();
            (known.write_at, known.waits_since) = (None, None);
            if known.unwritten.is_empty() {
                return Ok(());
            }
            (
                known.unwritten.clone(),
                known.in_file.clone(),
                known.settings.clone(),
                known.memory.clone(),
            )
        };
        let whole = || whole(&settings, &memory);
        let written = self.0.store.change(&changes, &seen, whole);
        let mut known = self.known();
        match written {
            Ok(written) => {
                // Пока писали, ползунок мог уйти дальше: новое значение ждёт своей записи.
                known
                    .unwritten
                    .retain(|key, change| changes.get(key) != Some(&*change));
                known.seen = written.stamp;
                known.glimpsed = None;
                let skipped = written
                    .found
                    .as_ref()
                    .and_then(|found| found.skipped.clone());
                known.is_fresh |= known.complaint.note(skipped);
                if let Some(found) = &written.found {
                    self.accept(&mut known, found, &changes);
                }
                known.in_file = written.now;
                Ok(())
            }
            Err(error) => {
                known.is_fresh |= known.complaint.note(Some(error.clone()));
                known.write_at = Some(Instant::now() + TRIES_AGAIN_AFTER);
                Err(error)
            }
        }
    }

    /// Берёт из файла то, что поменяли не здесь. `written` — своё, что легло в файл уже после того, как его прочитали; своё
    /// незаписанное новее и его.
    fn accept(&self, known: &mut Known, found: &Contents, written: &Changes) {
        let mut tree = tree_of(&found.settings);
        let before = tree_of(&*known.settings);
        let all = registry::settings();
        // Опечатка в файле — не повод терять то, что действует сейчас.
        for setting in all.iter().filter(|own| found.is_impossible(&own.key)) {
            put(&mut tree, &setting.key.0, setting.value_in(&before).clone());
        }
        // Своё незаписанное новее, кроме сброса, которого файл не дождался: ключ в нём уже сменили.
        let seen = std::mem::replace(&mut known.in_file, found.written.clone());
        let stays = |key: &Key, change: &Change| change.is_about(key, &seen, &found.written);
        known.unwritten.retain(|key, change| stays(key, change));
        let written = written.iter().filter(|(key, change)| stays(key, change));
        for (key, change) in written.chain(&known.unwritten) {
            if all.iter().any(|own| key.0.starts_with(&own.key.0)) {
                put(&mut tree, &key.0, change.value.clone());
            }
        }
        self.settle(known, held(&tree), Cause::kernel(), Origin::File);
    }

    /// Смотрит, не записал ли файл кто-то другой. Читают его, когда он перестал меняться: редакторы текста пишут не мигом, и
    /// половина файла выглядела бы как сброшенные настройки. Ответ — не застал ли взгляд его посреди записи.
    fn look(&self) -> Found {
        let _turn = self.turn_at_the_file();
        let now = self.0.store.stamp();
        {
            let mut known = self.known();
            let was_glimpsed = std::mem::replace(&mut known.glimpsed, now) == now;
            if now == known.seen {
                return Found::Same;
            }
            if !was_glimpsed {
                return Found::Change;
            }
            known.seen = now;
        }
        // Файл убрали: настройки открытой программы от этого не сбрасываются, и вернёт его следующая запись.
        if now.is_none() {
            return Found::Same;
        }
        let Loaded {
            contents, trouble, ..
        } = self.0.store.load();
        let mut known = self.known();
        let is_readable = trouble.as_ref().is_none_or(WorkspaceError::is_about_keys);
        let was_stuck = known.trouble().is_some();
        known.is_fresh |= known.complaint.note(trouble);
        if is_readable {
            self.accept(&mut known, &contents, &Changes::new());
            // Файл починили: можно дописать то, что ждало.
            if was_stuck && !known.unwritten.is_empty() {
                known.write_at = Some(Instant::now());
            }
        }
        Found::Same
    }

    /// Не пишет ли файл кто-то прямо сейчас: приметы у него новые, и второй раз их ещё не видели.
    fn is_file_busy(&self) -> bool {
        let now = self.0.store.stamp();
        let mut known = self.known();
        if now == known.seen || std::mem::replace(&mut known.glimpsed, now) == now {
            return false;
        }
        known.write_at = Some(Instant::now() + self.0.pace.looks.settling);
        true
    }
}

impl Known {
    fn trouble(&self) -> Option<WorkspaceError> {
        let about = self.complaint.about.clone();
        about.filter(|about| !about.is_about_keys())
    }

    fn answer(&self, names: Vec<&'static str>) -> Changed {
        Changed {
            version: self.version,
            names,
            trouble: self.trouble(),
        }
    }

    /// Эти перемены предстоит записать. Каждая следующая отодвигает срок: пишут, когда рука остановилась. Но не бесконечно.
    fn owe(&mut self, changes: Changes, pace: Pace) {
        self.unwritten.extend(changes);
        let now = Instant::now();
        let since = *self.waits_since.get_or_insert(now);
        self.write_at = Some((now + pace.written_after).min(since + pace.written_within));
    }
}

/// Прижимает к пределам каждое число дерева.
fn held(tree: &Value) -> Value {
    let mut held = tree.clone();
    for setting in registry::settings() {
        let value = setting.value_in(tree);
        if value.is_number() {
            put(&mut held, &setting.key.0, setting.held(value.clone()));
        }
    }
    held
}

/// Всё, что в файле обязано быть: чем настройки и память отличаются от исходных.
fn whole(settings: &WorkspaceSettings, memory: &WindowMemory) -> Changes {
    let usual = registry::usual();
    let mut all = changes_between(registry::settings(), (usual, &tree_of(settings)), usual);
    let usual = tree_of(&WindowMemory::default());
    let memory = tree_of(memory);
    all.extend(changes_between(
        registry::memory(),
        (&usual, &memory),
        &usual,
    ));
    all
}
