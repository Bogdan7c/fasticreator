//! Один сбой диска в одном обращении: проверки ломают их по очереди, пока не переберут все.
//!
//! Каждое обращение к диску под папкой проверки проходит сторожа ([`document::disk`]). Сперва сценарий идёт начисто, и сторож запоминает всё, о чём просили диск. Потом сценарий
//! повторяют столько раз, сколько было обращений, и каждый раз портят ровно одно: отказали, не ответили, убили программу перед ним или сразу после, подменили файл, испортили в нём
//! один знак, выключили питание.
//!
//! Питание здесь выключают честно: чего не просили сбросить на диск, того на нём и нет. Имя, под которое файл переехал, живёт в папке, и пока её не сбросили, после обрыва там прежнее.
use document::disk::{
    Op, Touch,
    watched::{Watched, Watches, errand, watch},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Дольше этого молчащий диск никого не держит: проверка обязана упасть, а не зависнуть.
const SILENT_AT_MOST: Duration = Duration::from_secs(60);

/// Какое это обращение. Имя у него одно и то же от прогона к прогону: потоков много, и счёт подряд каждый раз выходил бы другим.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    op: Op,
    file: String,
    /// Которое такое же по счёту.
    nth: usize,
}

impl Place {
    /// Первое такое обращение к этому файлу. `file` — путь от папки проверки.
    pub fn first(op: Op, file: &str) -> Self {
        Self {
            op,
            file: file.to_owned(),
            nth: 1,
        }
    }

    pub const fn is_first(&self) -> bool {
        self.nth == 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Диск отказал.
    Refused,
    /// Программу убили перед этим обращением.
    KilledBefore,
    /// И сразу после него.
    KilledAfter,
    /// Питание пропало сразу после него.
    PowerLost,
    /// Перед ним на место файла проекта легло чужое.
    Swapped,
    /// Диск не отвечает, пока жива программа.
    Silent,
    /// Перед ним в этом же файле испортился знак в таком по счёту поле.
    Spoilt(usize),
}

impl Fault {
    /// Долго ли проживать жизнь с таким сбоем.
    pub const fn is_slow(self) -> bool {
        matches!(self, Self::Swapped | Self::Silent | Self::Spoilt(_))
    }
}

/// Что испортить и где.
#[derive(Debug, Clone)]
pub struct Plan {
    pub at: Place,
    pub fault: Fault,
}

#[derive(Debug, Default)]
struct State {
    seen: BTreeMap<(Op, String), usize>,
    /// Все обращения начистую, по порядку.
    all: Vec<Place>,
    /// Сколько полей было в файле, который читали.
    fields: BTreeMap<Place, usize>,
    has_met: bool,
    /// Каким по счёту было обращение, которое сломали.
    met_at: usize,
    /// Что и за чем делало каждое дело.
    done: BTreeMap<u64, Vec<Done>>,
    touches: usize,
    came_too_late: bool,
    /// Программы больше нет: диска она уже не тронет.
    is_over: bool,
    /// Что вернётся после обрыва питания: имя и то, что под ним лежало.
    undone: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// Проекты и копии, какими их оставила чужая рука: подменила один файл или испортила.
    left_by_others: Vec<Vec<u8>>,
    /// Записанное, но не сброшенное: после обрыва под этим именем пусто.
    unsynced: BTreeSet<PathBuf>,
}

/// Обращение, которое уже было.
#[derive(Debug)]
struct Done {
    number: usize,
    op: Op,
    file: String,
}

/// Одна жизнь программы, в которой сломают одно обращение к диску или ни одного.
#[derive(Debug)]
pub struct Trial {
    root: PathBuf,
    plan: Option<Plan>,
    /// Файл проекта и то, чем его подменят.
    film: (PathBuf, Vec<u8>),
    state: Mutex<State>,
    is_over: Condvar,
}

/// Так отвечает диск программе, которой больше нет.
fn no_more() -> io::Error {
    io::Error::other("программа кончилась")
}

impl Trial {
    /// Ставит сторожа над папкой `root`.
    pub fn over(root: &Path, film: (PathBuf, Vec<u8>), plan: Option<Plan>) -> (Arc<Self>, Watched) {
        let trial = Arc::new(Self {
            root: root.canonicalize().unwrap(),
            plan,
            film,
            state: Mutex::default(),
            is_over: Condvar::new(),
        });
        let watched = watch(&trial.root, trial.clone());
        (trial, watched)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Все обращения и чем каждое можно сломать.
    ///
    /// Остановка между двумя взглядами ничем не отличается от остановки после последней перемены: на диске лежит то же самое. Поэтому убивают вокруг каждой перемены, а не вокруг каждого
    /// взгляда, и это всё равно полный перебор.
    pub fn faults(&self) -> Vec<Plan> {
        let state = self.state();
        let mut plans = Vec::new();
        for (number, at) in state.all.iter().enumerate() {
            let mut faults = vec![Fault::Refused, Fault::Swapped, Fault::Silent];
            if number == 0 {
                faults.push(Fault::KilledBefore);
            }
            if at.op.changes_the_disk() {
                faults.extend([Fault::KilledAfter, Fault::PowerLost]);
            }
            let fields = state.fields.get(at).copied().unwrap_or(0);
            faults.extend((0..fields).map(Fault::Spoilt));
            plans.extend(faults.into_iter().map(|fault| Plan {
                at: at.clone(),
                fault,
            }));
        }
        plans
    }

    /// Дошло ли до обращения, которое собирались сломать.
    pub fn has_met(&self) -> bool {
        self.state().has_met
    }

    /// Вмешались уже после последней сверки: файл проекта прочли, взглянули на саму копию и тут же её убрали. Закрыть такую щель нечем: удалить «если всё по-прежнему» системы не умеют.
    /// Было между ними что-нибудь ещё — это не щель, а ошибка.
    pub fn came_too_late(&self) -> bool {
        self.state().came_too_late
    }

    /// Запоминает обращение. Убирают копию — смотрит, не поздно ли вмешались.
    fn follow(&self, state: &mut State, op: Op, file: &str) {
        state.touches += 1;
        let number = state.touches;
        let film = self.name_of(&self.film.0);
        let met_at = state.has_met.then_some(state.met_at);
        let done = state.done.entry(errand()).or_default();
        if op == Op::Remove && file.ends_with(".fcreator") {
            let before = done.iter().rev();
            let mut before = before.skip_while(|done| done.op == Op::Look && done.file == file);
            let last_look = before
                .by_ref()
                .take_while(|done| done.file == film)
                .find(|done| done.op == Op::Read);
            state.came_too_late |=
                last_look.is_some_and(|look| met_at.is_some_and(|met_at| met_at > look.number));
        }
        done.push(Done {
            number,
            op,
            file: file.to_owned(),
        });
    }

    /// Что лежало на диске сразу после чужой руки: этому пропадать уже не с чего.
    pub fn left_by_others(&self) -> Vec<Vec<u8>> {
        self.state().left_by_others.clone()
    }

    /// Кончилась ли программа.
    pub fn is_over(&self) -> bool {
        self.state().is_over
    }

    /// Программы больше нет, чем бы ни была занята: диск отпускает всех, кого держал, и ничего им уже не сделает.
    pub fn ends(&self) {
        self.state().is_over = true;
        self.is_over.notify_all();
    }

    /// Следующий запуск: диск снова отвечает, и ломают его дальше. Зовут, когда прежней программы уже нет.
    pub fn begins_again(&self) {
        self.state().is_over = false;
    }

    /// Питание пропало. Зовут, когда программы уже нет.
    pub fn loses_power(&self) {
        let mut state = self.state();
        assert!(state.is_over, "программа ещё жива");
        for (path, former) in std::mem::take(&mut state.undone).into_iter().rev() {
            match former {
                Some(former) => fs::write(&path, former).unwrap(),
                None => drop(fs::remove_file(&path)),
            }
        }
        for path in std::mem::take(&mut state.unsynced) {
            if path.exists() {
                fs::write(&path, []).unwrap();
            }
        }
    }

    fn name_of(&self, path: &Path) -> String {
        let own = path.strip_prefix(&self.root).unwrap_or(path);
        let parts = own.iter().map(|part| plain(&part.to_string_lossy()));
        parts.collect::<Vec<_>>().join("/")
    }

    fn place_of(&self, state: &mut State, touch: &Touch<'_>) -> Place {
        let file = self.name_of(touch.path);
        let seen = state.seen.entry((touch.op, file.clone())).or_default();
        *seen += 1;
        Place {
            op: touch.op,
            file,
            nth: *seen,
        }
    }

    fn waits_until_over(&self, state: MutexGuard<'_, State>) {
        let until = Instant::now() + SILENT_AT_MOST;
        let goes_on = |state: &mut State| !state.is_over && Instant::now() < until;
        drop(
            self.is_over
                .wait_timeout_while(state, SILENT_AT_MOST, goes_on),
        );
    }
}

impl Watches for Trial {
    fn before(&self, touch: &Touch<'_>) -> io::Result<()> {
        let mut state = self.state();
        if state.is_over {
            return Err(no_more());
        }
        let place = self.place_of(&mut state, touch);
        let Some(plan) = &self.plan else {
            if touch.op == Op::Read
                && let Ok(text) = fs::read_to_string(touch.path)
            {
                state.fields.insert(place.clone(), fields_of(&text).len());
            }
            state.all.push(place);
            remember(&mut state, touch);
            return Ok(());
        };
        if plan.at == place {
            state.has_met = true;
            state.met_at = state.touches + 1;
        }
        self.follow(&mut state, touch.op, &place.file);
        if plan.at != place {
            remember(&mut state, touch);
            return Ok(());
        }
        match plan.fault {
            Fault::Refused => return Err(io::Error::from_raw_os_error(EIO)),
            Fault::KilledBefore => {
                drop(state);
                self.ends();
                return Err(no_more());
            }
            Fault::KilledAfter | Fault::PowerLost => {}
            Fault::Swapped => {
                let (film, theirs) = &self.film;
                // Чужая программа своё на диск сбросила.
                state.undone.retain(|(path, _)| path != film);
                fs::write(film, theirs).unwrap();
                state.left_by_others = films_under(&self.root);
            }
            Fault::Silent => {
                self.waits_until_over(state);
                return Err(no_more());
            }
            Fault::Spoilt(field) => {
                spoil(touch.path, field);
                state.left_by_others = films_under(&self.root);
            }
        }
        remember(&mut state, touch);
        Ok(())
    }

    fn after(&self, touch: &Touch<'_>, done: Result<(), &io::Error>) -> io::Result<()> {
        let mut state = self.state();
        if state.is_over {
            return Err(no_more());
        }
        if done.is_ok() {
            took_effect(&mut state, touch);
        }
        let file = self.name_of(touch.path);
        let nth = state.seen.get(&(touch.op, file.clone())).copied();
        let Some(plan) = &self.plan else {
            return Ok(());
        };
        let is_here = plan.at.op == touch.op && plan.at.file == file && Some(plan.at.nth) == nth;
        if is_here && matches!(plan.fault, Fault::KilledAfter | Fault::PowerLost) {
            drop(state);
            self.ends();
            return Err(no_more());
        }
        Ok(())
    }
}

/// Общая ошибка устройства: номер её у всех систем семейства Unix один.
const EIO: i32 = 5;

/// Запоминает, что вернётся после обрыва питания. Зовут раньше самого дела: прежнее ещё на месте.
fn remember(state: &mut State, touch: &Touch<'_>) {
    let former = match touch.op {
        // Занятое имя не займут: терять здесь нечего.
        Op::Create if touch.path.exists() => return,
        Op::Create => None,
        Op::Rename => fs::read(touch.path).ok(),
        _ => return,
    };
    // Прежнее под этим именем уже помнят: до него обрыв и вернёт.
    if !state.undone.iter().any(|(path, _)| path == touch.path) && !touch.path.is_dir() {
        state.undone.push((touch.path.to_owned(), former));
    }
}

/// Дело сделано: что после этого переживёт обрыв питания.
fn took_effect(state: &mut State, touch: &Touch<'_>) {
    match touch.op {
        Op::Write => _ = state.unsynced.insert(touch.path.to_owned()),
        Op::Sync => {
            state.unsynced.remove(touch.path);
            let is_here = |path: &Path| path.parent() == Some(touch.path);
            state.undone.retain(|(path, _)| !is_here(path));
        }
        Op::Rename => {
            if let Some(from) = touch.from
                && state.unsynced.remove(from)
            {
                state.unsynced.insert(touch.path.to_owned());
            }
        }
        _ => {}
    }
}

/// Содержимое всех проектов и копий под папкой.
fn films_under(folder: &Path) -> Vec<Vec<u8>> {
    let mut films = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return films;
    };
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            films.extend(films_under(&path));
        } else if path.extension().is_some_and(|kind| kind == "fcreator") {
            films.extend(fs::read(&path));
        }
    }
    films
}

/// Имя файла без того, что в каждом прогоне своё: номеров процесса, отпечатков пути и отметок работы.
fn plain(name: &str) -> String {
    let endings = [".tmp", ".part", ".answer", ".folder", ".saved-to"];
    let Some(ending) = endings.iter().find(|ending| name.ends_with(**ending)) else {
        return name.to_owned();
    };
    let own = name
        .split(".fcreator")
        .next()
        .filter(|own| own.len() + ending.len() < name.len());
    let is_draft = name.ends_with(".tmp");
    match own.filter(|_| is_draft) {
        Some(own) => format!("{own}#{ending}"),
        None => format!("#{ending}"),
    }
}

/// Сколько полей портить: всё, по чему судят о работе, стоит в начале файла.
const FIELDS_AT_MOST: usize = 16;

/// Где начинаются значения первых полей файла.
fn fields_of(text: &str) -> Vec<usize> {
    let values = text.match_indices("\":").filter_map(|(at, _)| {
        let value = &text[at + 2..];
        let start = value.find(|sign: char| sign.is_ascii_alphanumeric())?;
        // Вложенное посчитают само по себе.
        let is_plain = !value[..start].contains(['{', '[']);
        is_plain.then_some(at + 2 + start)
    });
    values.take(FIELDS_AT_MOST).collect()
}

/// Портит один знак, а время файла оставляет прежним: диск о порче не рассказывает.
fn spoil(path: &Path, field: usize) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Some(at) = fields_of(&text).get(field).copied() else {
        return;
    };
    let written_at = fs::metadata(path).unwrap().modified().unwrap();
    let mut spoilt = text.into_bytes();
    spoilt[at] = b'~';
    fs::write(path, spoilt).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(written_at).unwrap();
}
