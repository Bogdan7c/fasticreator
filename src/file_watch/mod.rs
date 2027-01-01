//! Чужие файлы, за которыми идёт проект: рисунки SVG, таблицы. Здесь их читают целиком и замечают, что они изменились.
//!
//! Что файл сменился, решает взгляд на него, а не событие файловой системы: он одинаково работает и на сетевых дисках, и когда программа подменяет файл целиком.
//! События только говорят, что посмотреть пора ([`listening`]): пока их нет, обходят редко. О переменах наблюдатель лишь помнит и звонит: читать и править — дело
//! того, кому он звонит.
mod listening;

use crate::disk_news::{Found, Heard, LookPace, Looks};
use document::file_stamp::FileStamp;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::Builder,
    time::{Duration, Instant},
};

/// Крупнее файл не читают: он целиком лёг бы в память. Не настройка, а предохранитель от случайно выбранной выгрузки или видео с чужим расширением.
pub(crate) const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// По стольку читают за раз: между кусками спрашивают, не пора ли бросить.
const CHUNK: u64 = 1024 * 1024;

/// Почему файла не прочесть.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unreadable {
    Missing,
    NoPermission,
    /// Папка, труба или устройство под именем файла: читать такое можно без конца.
    NotAFile,
    TooLarge,
    /// Его меняли, пока читали: прочитанному веры нет.
    Changed,
    Stopped,
    Disk(io::ErrorKind),
}

impl From<io::Error> for Unreadable {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::NoPermission,
            other => Self::Disk(other),
        }
    }
}

/// Читает файл целиком. `should_stop` спрашивают на каждом куске.
pub(crate) fn read_whole(
    path: &Path,
    should_stop: impl Fn() -> bool,
) -> Result<Vec<u8>, Unreadable> {
    // Раньше открытия: трубу само открытие ждало бы вечно.
    let before = fs::metadata(path)?;
    if !before.is_file() {
        return Err(Unreadable::NotAFile);
    }
    let file = fs::File::open(path)?;
    let mut content = Vec::new();
    // Байт сверх предела отличает файл ровно в предел от того, что больше: пока его читают, он растёт.
    let mut limited = (&file).take(MOST_BYTES + 1);
    loop {
        if should_stop() {
            return Err(Unreadable::Stopped);
        }
        if (&mut limited).take(CHUNK).read_to_end(&mut content)? == 0 {
            break;
        }
    }
    if content.len() as u64 > MOST_BYTES {
        return Err(Unreadable::TooLarge);
    }
    if FileStamp::at(path) != Some(FileStamp::of(&before)) {
        return Err(Unreadable::Changed);
    }
    Ok(content)
}

/// После стольких обходов о файле говорят вслух: он всё ещё меняется, или диск о нём молчит. Не настройка: сам срок задаёт частота обходов, а это — чтобы не пугать
/// каждой записью.
const LOOKS_BEFORE_WORD: u32 = 20;
/// Во сколько раз реже смотрят, пока система о файлах рассказывает, а новостей нет. Не настройка: сам срок человек задаёт, а на сетевом диске, о чужой правке на
/// котором системе не известно, перемену увидят через столько же раз больше.
const TIMES_RARER: u32 = 20;
/// Столько смотрящих ждут молчащих дисков, прежде чем нового не дадут: каждый держит поток, пока диск не отзовётся.
const MOST_SILENT: usize = 4;

/// Каким стоит файл, когда его никто не трогает.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    Here(FileStamp),
    /// Под этим именем папка, труба или устройство.
    NotAFile,
    /// Файла нет.
    Gone,
}

impl Standing {
    fn at(path: &Path) -> Self {
        match fs::metadata(path) {
            Ok(own) if own.is_file() => Self::Here(FileStamp::of(&own)),
            Ok(_) => Self::NotAFile,
            Err(_) => Self::Gone,
        }
    }

    /// Одной строкой, чтобы сравнивать.
    pub(crate) fn written_out(&self) -> String {
        match self {
            Self::Here(stamp) => stamp.written_out(),
            Self::NotAFile => "not a file".to_owned(),
            Self::Gone => "gone".to_owned(),
        }
    }
}

/// Почему о файле пока нечего сказать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unsettled {
    /// Он меняется чаще, чем на него смотрят.
    KeepsChanging,
    /// Диск на вопрос о нём не отвечает.
    DiskIsSilent,
}

/// Каким файл застали впервые и каким он стоит теперь. Тот, кто спрашивает, мог и опоздать: между ними файл успевает смениться.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stood {
    pub first: Standing,
    pub now: Standing,
}

#[derive(Default)]
struct Known {
    /// Каким его застали, когда стали следить.
    first: Option<Standing>,
    /// Каким он стоял, когда перестал меняться.
    settled: Option<Standing>,
    /// Где он тогда лежал на самом деле: имя могло быть и ссылкой.
    real: Option<PathBuf>,
    /// Каким его видели в прошлый обход: он сменился, но, может быть, его ещё пишут.
    seen: Option<Standing>,
    /// Сколько обходов подряд он другой.
    changes: u32,
    is_silent: bool,
}

impl Known {
    fn restless() -> Self {
        Self {
            first: Some(Standing::Gone),
            settled: Some(Standing::Gone),
            ..Self::default()
        }
    }

    /// Запоминает взгляд. Ответ — есть ли что рассказать. Программы пишут файл не мигом, и половина таблицы выглядела бы как исчезнувшие строки, поэтому перемене верят
    /// со второго взгляда. Первому верят сразу: пока проект был закрыт, файл мог измениться.
    fn look(&mut self, now: Standing) -> bool {
        let before = (self.settled, self.unsettled());
        self.is_silent = false;
        let is_settled = self.settled.is_none() || self.seen == Some(now);
        self.seen = Some(now);
        self.first.get_or_insert(now);
        if is_settled {
            self.settled = Some(now);
            self.changes = 0;
        } else {
            self.changes = self.changes.saturating_add(1);
        }
        before != (self.settled, self.unsettled())
    }

    /// Запоминает, куда ведёт имя. Пока не верят самому файлу, не верят и этому. Ответ — есть ли что рассказать.
    fn leads_to(&mut self, now: Standing, real: Option<PathBuf>) -> bool {
        if self.settled != Some(now) || self.real == real {
            return false;
        }
        self.real = real;
        true
    }

    /// Застали ли файл таким же, каким ему поверили.
    fn is_settled(&self) -> bool {
        self.seen == self.settled
    }

    fn unsettled(&self) -> Option<Unsettled> {
        if self.is_silent {
            Some(Unsettled::DiskIsSilent)
        } else if self.changes >= LOOKS_BEFORE_WORD {
            Some(Unsettled::KeepsChanging)
        } else {
            None
        }
    }
}

#[derive(Default)]
struct State {
    files: BTreeMap<PathBuf, Known>,
    every: Duration,
    /// На какой файл смотрят прямо сейчас и с каких пор.
    at: Option<(PathBuf, Instant)>,
    /// Который по счёту смотрит. Прежний, завис он или нет, своё дело доделает и уйдёт.
    looker: u64,
    /// Сколько смотрящих ждут молчащих дисков.
    silent: usize,
    /// Смотреть некому: нового не дали. Место займёт первый, кого отпустит диск.
    is_vacant: bool,
    is_over: bool,
    listening: listening::Listening,
}

struct Shared {
    state: Mutex<State>,
    moved: Condvar,
    ring: Box<dyn Fn() + Send + Sync>,
    #[cfg(test)]
    before_look: Mutex<Option<BeforeLook>>,
}

#[cfg(test)]
type BeforeLook = Arc<dyn Fn(&Path) + Send + Sync>;

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn look_at(&self, path: &Path) -> Standing {
        #[cfg(test)]
        {
            let hook = self.before_look.lock().unwrap().clone();
            hook.iter().for_each(|hook| hook(path));
        }
        Standing::at(path)
    }
}

/// Наблюдатель. Поток, который зависнет вместе с диском, держит один файл, а за остальными смотрит следующий.
pub(crate) struct FileWatch(Arc<Shared>);

impl FileWatch {
    /// `ring` зовут из чужого потока, когда о каком-нибудь файле есть что сказать.
    pub(crate) fn start(ring: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            moved: Condvar::new(),
            ring: Box::new(ring),
            #[cfg(test)]
            before_look: Mutex::default(),
        });
        let watch = Self(Arc::clone(&shared));
        start_looker(&shared, 0)?;
        listening::start(&shared)?;
        let guard = Builder::new().name("files-guard".to_owned());
        guard.spawn(move || guard_lookers(&shared))?;
        Ok(watch)
    }

    /// Следит ровно за этими файлами и смотрит на каждый раз в `every`. На новый — сразу. Диска здесь нет: зовут откуда угодно.
    pub(crate) fn keep(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::default);
    }

    /// То же о файлах, которые только что менялись: первому взгляду не верят и на новых. Пока два взгляда подряд не застанут такой файл одинаковым, он стоит как
    /// [`Standing::Gone`].
    pub(crate) fn keep_restless(&self, paths: &BTreeSet<PathBuf>, every: Duration) {
        self.keep_as(paths, every, Known::restless);
    }

    fn keep_as(&self, paths: &BTreeSet<PathBuf>, every: Duration, fresh: fn() -> Known) {
        let mut state = self.0.state();
        let is_same = state.every == every && state.files.keys().eq(paths);
        if is_same {
            return;
        }
        state.every = every;
        state.files.retain(|path, _| paths.contains(path));
        for path in paths {
            if !state.files.contains_key(path) {
                state.files.insert(path.clone(), fresh());
                // Верят не с первого взгляда, а подписка на папку могла остаться прежней: без этого второго взгляда ждали бы, как редкого.
                state.listening.hear_news();
            }
        }
        drop(state);
        self.0.moved.notify_all();
    }

    /// Каким он стоит. `None` — на него ещё не смотрели.
    pub(crate) fn settled(&self, path: &Path) -> Option<Standing> {
        self.0.state().files.get(path)?.settled
    }

    /// То же вместе с первым взглядом.
    pub(crate) fn stood(&self, path: &Path) -> Option<Stood> {
        let state = self.0.state();
        let known = state.files.get(path)?;
        Some(Stood {
            first: known.first?,
            now: known.settled?,
        })
    }

    /// Каким он стоит и под каким настоящим путём. `None` — на него ещё не смотрели.
    pub(crate) fn place(&self, path: &Path) -> Option<(Standing, Option<PathBuf>)> {
        let state = self.0.state();
        let known = state.files.get(path)?;
        Some((known.settled?, known.real.clone()))
    }

    pub(crate) fn unsettled(&self, path: &Path) -> Option<Unsettled> {
        self.0.state().files.get(path)?.unsettled()
    }

    /// Смотрит на всё сейчас же, в этом потоке.
    #[cfg(test)]
    pub(crate) fn look_now(&self) {
        let paths: Vec<PathBuf> = self.0.state().files.keys().cloned().collect();
        for path in paths {
            let (now, real) = (Standing::at(&path), fs::canonicalize(&path).ok());
            if let Some(known) = self.0.state().files.get_mut(&path) {
                known.look(now);
                known.leads_to(now, real);
            }
        }
    }

    /// Каждый взгляд на диск начнётся с этого: так он зависает.
    #[cfg(test)]
    pub(crate) fn before_look(&self, deed: impl Fn(&Path) + Send + Sync + 'static) {
        *self.0.before_look.lock().unwrap() = Some(Arc::new(deed));
    }
}

impl Drop for FileWatch {
    /// Ждать потоки незачем: они могли зависнуть, а терять им нечего.
    fn drop(&mut self) {
        self.0.state().is_over = true;
        self.0.moved.notify_all();
    }
}

fn start_looker(shared: &Arc<Shared>, number: u64) -> io::Result<()> {
    let shared = Arc::clone(shared);
    let thread = Builder::new().name("files-watch".to_owned());
    thread.spawn(move || look_around(&shared, number)).map(drop)
}

/// Обходит файлы, пока его не сменят.
fn look_around(shared: &Shared, mut number: u64) {
    let mut looks = Looks::new(pace_of(shared.state().every));
    loop {
        // Какие файлы были в начале обхода: появится другой посреди него — обойдут ещё раз сразу.
        let (known, round): (Vec<PathBuf>, Vec<PathBuf>) = {
            let state = shared.state();
            let files = state.files.iter();
            // О молчащем спрашивает тот, кто на нём завис.
            let files = files.filter(|(_, known)| !known.is_silent);
            let round = files.map(|(path, _)| path.clone()).collect();
            (state.files.keys().cloned().collect(), round)
        };
        let mut found = Found::Same;
        for path in round {
            {
                let mut state = shared.state();
                if state.is_over || state.looker != number {
                    return;
                }
                if !state.files.contains_key(&path) {
                    continue;
                }
                state.at = Some((path.clone(), Instant::now()));
            }
            let now = shared.look_at(&path);
            let real = fs::canonicalize(&path).ok();
            let mut state = shared.state();
            let mut is_replaced = state.looker != number;
            if is_replaced {
                state.silent -= 1;
                if std::mem::take(&mut state.is_vacant) {
                    number = state.looker;
                    is_replaced = false;
                }
            } else {
                state.at = None;
            }
            let known = state.files.get_mut(&path);
            let (has_news, is_settled) = known.map_or((false, true), |own| {
                let is_changed = own.look(now);
                let has_news = own.leads_to(now, real) || is_changed;
                (has_news, own.is_settled())
            });
            if has_news || !is_settled {
                found = Found::Change;
            }
            drop(state);
            if has_news {
                (shared.ring)();
            }
            if is_replaced {
                return;
            }
        }
        let mut state = shared.state();
        if state.is_over || state.looker != number {
            return;
        }
        let looked = Instant::now();
        looks.set_pace(pace_of(state.every));
        looks.looked(looked, found);
        if found == Found::Change {
            state.listening.check_again();
            shared.moved.notify_all();
        }
        let is_calm = |state: &mut State| {
            !state.is_over && state.looker == number && state.files.keys().eq(&known)
        };
        // Следить не за чем — спят, пока не появится.
        if known.is_empty() {
            drop(shared.moved.wait_while(state, is_calm));
            continue;
        }
        while is_calm(&mut state) {
            if state.listening.take_news() {
                looks.hear_news();
            }
            looks.rely_on(if state.listening.hears_all_of(&known) {
                Heard::Everything
            } else {
                Heard::NotAll
            });
            let left = looks.next(looked).saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let has_no_news = |state: &mut State| is_calm(state) && !state.listening.has_news();
            let waited = shared.moved.wait_timeout_while(state, left, has_no_news);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

const fn pace_of(every: Duration) -> LookPace {
    LookPace {
        settling: every,
        quiet: every.saturating_mul(TIMES_RARER),
    }
}

/// Замечает, что смотрящий завис на каком-то файле, и ставит к остальным другого.
fn guard_lookers(shared: &Arc<Shared>) {
    let mut state = shared.state();
    while !state.is_over {
        // Диск, который молчит дольше стольких обходов, ответит нескоро.
        let patience = state.every * LOOKS_BEFORE_WORD;
        let left = state
            .at
            .as_ref()
            .map(|(_, since)| patience.saturating_sub(since.elapsed()));
        if left != Some(Duration::ZERO) || state.files.is_empty() {
            // Пока смотреть не на что, спят до первой перемены; дальше заглядывают не чаще, чем кончается терпение.
            state = if state.files.is_empty() {
                let waited = shared.moved.wait(state);
                waited.unwrap_or_else(PoisonError::into_inner)
            } else {
                let nap = left.unwrap_or(patience).max(state.every);
                let waited = shared.moved.wait_timeout(state, nap);
                waited.unwrap_or_else(PoisonError::into_inner).0
            };
            continue;
        }
        let Some((path, _)) = state.at.take() else {
            continue;
        };
        if let Some(known) = state.files.get_mut(&path) {
            known.is_silent = true;
        }
        state.silent += 1;
        state.looker += 1;
        state.is_vacant = state.silent > MOST_SILENT;
        let (number, is_vacant) = (state.looker, state.is_vacant);
        drop(state);
        eprintln!("Диск не отвечает о файле {}", path.display());
        (shared.ring)();
        if !is_vacant && let Err(error) = start_looker(shared, number) {
            eprintln!("За файлами проекта дальше смотреть некому: {error}");
        }
        state = shared.state();
    }
}

#[cfg(test)]
mod unheard_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::sync::mpsc::channel;

    const PATIENCE: Duration = Duration::from_secs(20);

    fn here(path: &Path) -> Option<Standing> {
        Some(Standing::Here(FileStamp::at(path).unwrap()))
    }

    #[test]
    fn a_change_is_believed_when_it_stops_changing() {
        let folder = TempDir::new("watch");
        let file = folder.file("cities.csv");
        fs::write(&file, "one").unwrap();
        let mut known = Known::default();
        assert!(known.look(Standing::at(&file)), "первый раз — сразу");
        let first = known.settled;
        assert_eq!(first, here(&file));
        assert!(!known.look(Standing::at(&file)));
        for half in ["", "one, tw", "one, two, th"] {
            fs::write(&file, half).unwrap();
            assert!(!known.look(Standing::at(&file)), "ещё пишут: {half:?}");
            assert_eq!(known.settled, first);
        }
        assert!(known.look(Standing::at(&file)));
        assert_eq!(known.settled, here(&file));
        // Пропал насовсем — об этом говорят, но не с первого взгляда: его могли просто подменять.
        fs::remove_file(&file).unwrap();
        assert!(!known.look(Standing::at(&file)));
        assert!(known.look(Standing::at(&file)));
        assert_eq!(known.settled, Some(Standing::Gone));
        // Кто спросил только теперь, узнаёт и о том, каким файл застали сначала.
        assert_eq!(known.first, first);
    }

    /// Файл пишут чаще, чем на него смотрят. Прочесть его нельзя, но и молчать об этом нельзя; успокоился — всё как обычно.
    #[test]
    fn a_file_that_never_rests_is_told_about() {
        let folder = TempDir::new("watch-restless");
        let file = folder.file("log.csv");
        let mut known = Known::default();
        let mut told = 0;
        for size in 0..=LOOKS_BEFORE_WORD as usize {
            fs::write(&file, "x".repeat(size)).unwrap();
            told += u32::from(known.look(Standing::at(&file)));
        }
        assert_eq!(told, 2, "сначала первый взгляд, потом беда");
        assert_eq!(known.unsettled(), Some(Unsettled::KeepsChanging));
        assert!(known.look(Standing::at(&file)));
        assert_eq!(known.unsettled(), None);
        assert_eq!(known.settled, here(&file));
    }

    /// Диск одного файла завис. О нём говорят, а за остальными смотрят и дальше; ожил — виден и он.
    #[test]
    fn a_dead_disk_holds_only_its_own_file() {
        let folder = TempDir::new("watch-dead");
        let (dead, alive) = (folder.file("dead.csv"), folder.file("live.csv"));
        fs::write(&dead, "1").unwrap();
        fs::write(&alive, "1").unwrap();
        let (ring, rung) = channel();
        let watch = FileWatch::start(move || {
            let _ = ring.send(());
        })
        .unwrap();
        let (wake, asleep) = channel::<()>();
        let asleep = Mutex::new(asleep);
        watch.before_look(move |path| {
            if path.ends_with("dead.csv") {
                let _ = asleep.lock().unwrap().recv();
            }
        });
        let every = Duration::from_millis(5);
        watch.keep(&BTreeSet::from([dead.clone(), alive.clone()]), every);
        let until = |what: &str, is_so: &dyn Fn() -> bool| {
            let deadline = Instant::now() + PATIENCE;
            while !is_so() {
                assert!(Instant::now() < deadline, "не дождались: {what}");
                let _ = rung.recv_timeout(every);
            }
        };
        until("слова о диске", &|| {
            watch.unsettled(&dead) == Some(Unsettled::DiskIsSilent)
        });
        until("соседа", &|| watch.settled(&alive) == here(&alive));
        fs::write(&alive, "12").unwrap();
        until("перемены соседа", &|| {
            watch.settled(&alive) == here(&alive)
        });
        assert_eq!(watch.settled(&dead), None);
        // Диск отпустил: и зависший, и все следующие взгляды проходят.
        drop(wake);
        until("ожившего", &|| {
            watch.settled(&dead) == here(&dead) && watch.unsettled(&dead).is_none()
        });
    }

    /// Файл, который никто не трогает, почти не обходят, а перемену видят гораздо раньше редкого взгляда: о ней рассказала система.
    #[test]
    fn a_calm_file_is_seldom_looked_at_and_a_change_is_seen_at_once() {
        const EVERY: Duration = Duration::from_millis(500);
        let folder = TempDir::new("watch-calm");
        let file = folder.file("cities.csv");
        fs::write(&file, "one").unwrap();
        let (ring, rung) = channel();
        let watch = FileWatch::start(move || {
            let _ = ring.send(());
        })
        .unwrap();
        let looks = Arc::new(Mutex::new(Vec::new()));
        watch.before_look({
            let looks = Arc::clone(&looks);
            move |_| looks.lock().unwrap().push(Instant::now())
        });
        watch.keep(&BTreeSet::from([file.clone()]), EVERY);
        rung.recv_timeout(PATIENCE).unwrap();
        // Первые взгляды частые: проверяют, не пишут ли файл прямо сейчас и что было до подписки.
        std::thread::sleep(EVERY * 5);
        let before = looks.lock().unwrap().len();
        std::thread::sleep(EVERY * 4);
        let seen = looks.lock().unwrap().clone();
        assert!(seen.len() <= before + 1, "спокойный файл обходят: {seen:?}");
        fs::write(&file, "one, two").unwrap();
        let next_rare = *seen.last().unwrap() + EVERY * TIMES_RARER;
        while watch.settled(&file) != here(&file) {
            let left = next_rare.saturating_duration_since(Instant::now());
            rung.recv_timeout(left)
                .expect("о перемене узнали бы только редким взглядом");
        }
    }

    /// Файл отпустили и тут же взяли снова: подписка на его папку осталась прежней, и новости о нём не будет. Второй взгляд всё равно скорый.
    #[test]
    fn a_file_followed_again_is_soon_believed() {
        const EVERY: Duration = Duration::from_millis(300);
        let folder = TempDir::new("watch-again");
        let file = folder.file("cities.csv");
        fs::write(&file, "one").unwrap();
        let (ring, rung) = channel();
        let watch = FileWatch::start(move || {
            let _ = ring.send(());
        })
        .unwrap();
        let files = BTreeSet::from([file.clone()]);
        let is_believed = |within: Duration| {
            let until = Instant::now() + within;
            while watch.settled(&file) != here(&file) {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return false;
                }
                let _ = rung.recv_timeout(left);
            }
            true
        };
        watch.keep_restless(&files, EVERY);
        assert!(is_believed(PATIENCE));
        // Частые взгляды кончились: дальше файл обходят редко.
        std::thread::sleep(EVERY * 5);
        watch.keep(&BTreeSet::new(), EVERY);
        watch.keep_restless(&files, EVERY);
        assert!(
            is_believed(EVERY * TIMES_RARER / 2),
            "ждали редкого взгляда"
        );
    }

    #[test]
    fn what_is_not_a_plain_file_is_refused() {
        let folder = TempDir::new("watch-odd");
        let read = |path: &Path| read_whole(path, || false);
        assert_eq!(read(folder.path()), Err(Unreadable::NotAFile));
        assert_eq!(read(&folder.file("none.csv")), Err(Unreadable::Missing));
        let huge = folder.file("huge.csv");
        // Дырявый файл: на диске места не занимает.
        let size = fs::File::create(&huge).unwrap().set_len(MOST_BYTES + 1);
        size.unwrap();
        assert_eq!(read(&huge), Err(Unreadable::TooLarge));
        assert_eq!(read_whole(&huge, || true), Err(Unreadable::Stopped));
        let own = folder.file("own.csv");
        fs::write(&own, "a,b").unwrap();
        assert_eq!(read(&own), Ok(b"a,b".to_vec()));
    }

    /// Труба под именем файла не вешает того, кто за неё взялся.
    #[cfg(unix)]
    #[test]
    fn a_pipe_is_not_waited_for() {
        let folder = TempDir::new("watch-pipe");
        let pipe = folder.file("pipe.csv");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert_eq!(read_whole(&pipe, || false), Err(Unreadable::NotAFile));
    }
}
