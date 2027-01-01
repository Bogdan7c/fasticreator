//! Поиск работы, которая осталась от прошлых запусков.
//!
//! Каждое место смотрит свой поток, и ждут каждое само по себе: одна зависшая папка чужих копий не прячет. Найденное отдают сразу, а место,
//! которое ответило позже, предложит своё позже.
//!
//! Предлагают не всё, что лежит. Копию, вся работа которой уже есть в файле проекта или в другой копии, поновее, открывать незачем: человек
//! получил бы старое поверх нового. А сомневаются — предлагают.
use super::{Kind, LOST, LeftCopy, Lost, Place, SafePlaces, TOLD};
use crate::{
    project_file::{FilePrint, WorkMark, WorkMarks, file_covers},
    session::project::{
        copies::{NOTE, Note},
        names::is_project_name,
    },
    terminal::say,
};
use document::file_lock::{FileLock, NoLock};
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant, SystemTime},
};

/// Сколько ждать каждого места, где могла остаться копия. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не должно не
/// открыться. Чего не дождались, предложат, когда оно ответит.
pub(super) const PLACES_ANSWER_WITHIN: Duration = Duration::from_millis(500);

/// Сколько ждать файлов, в которых работа копии могла уже лежать. Не настройка: прочесть надо первые строки, и исправный диск успевает за
/// миллисекунды. Не ответил — копию предложат, даже если она и лишняя.
pub(super) const FILES_ANSWER_WITHIN: Duration = Duration::from_millis(250);

/// Что осталось от прошлых запусков и о чём человеку ещё не сказали.
#[derive(Debug, Default)]
pub struct LeftOver {
    /// Копии несохранённой работы, самая свежая первая.
    pub copies: Vec<Offered>,
    /// Записки о работе, которую не удалось записать нигде.
    pub lost: Vec<(PathBuf, Lost)>,
}

/// Копия, о которой спросят человека.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub copy: LeftCopy,
    /// Когда эту работу сберегли.
    pub kept_at: SystemTime,
}

impl LeftOver {
    pub const fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.lost.is_empty()
    }

    /// Добавляет найденное позже. Каждая находка уже сверена с прежними.
    pub fn add(&mut self, mut later: Self) {
        self.copies.append(&mut later.copies);
        self.lost.append(&mut later.lost);
    }
}

/// Поиск, который идёт.
#[derive(Debug)]
pub struct Search {
    news: Receiver<News>,
    /// Сколько мест ещё не ответило.
    silent: usize,
    /// Всё, что уже нашли: опоздавшее сверяют и с ним.
    found: Vec<Found>,
    told: Vec<LeftCopy>,
    patience: Duration,
}

#[derive(Debug)]
enum News {
    Copy(Found),
    Lost(PathBuf, Lost),
    /// О копии человек знает, хотя записка рядом с ней говорит другое: переписать её было нельзя.
    Told(LeftCopy),
    /// Место осмотрели целиком.
    Over,
}

/// Копия, о которой человеку ещё не говорили.
#[derive(Debug, Clone)]
struct Found {
    written_at: SystemTime,
    copy: LeftCopy,
    marks: WorkMarks,
    /// Её держит живое окно. Спрашивать о ней нечего, а прежние копии той же работы лишние и при ней.
    is_held: bool,
}

impl Found {
    /// Есть ли вся её работа и в `other`. Лежит в обеих одно и то же — лишняя та, что старше.
    fn is_spare_beside(&self, other: &Self) -> bool {
        let covers = |one: &Self, two: &Self| {
            let mark = two.marks.own();
            mark.is_some_and(|mark| one.marks.cover(&mark))
        };
        covers(other, self) && (!covers(self, other) || self.age() < other.age())
    }

    fn offered(&self) -> Offered {
        Offered {
            copy: self.copy.clone(),
            kept_at: self.written_at,
        }
    }

    fn age(&self) -> (SystemTime, &Path) {
        (self.written_at, &self.copy.path)
    }
}

/// Рассказывает о конце, даже если поиск упал посреди места.
struct TellsTheEnd<Wake: Fn()> {
    tell: Sender<News>,
    wake: Wake,
}

impl<Wake: Fn()> Drop for TellsTheEnd<Wake> {
    fn drop(&mut self) {
        // Слушать перестали — рассказывать некому.
        let _ = self.tell.send(News::Over);
        (self.wake)();
    }
}

impl Search {
    /// `beside` — файлы, рядом с которыми тоже стоит посмотреть. `wake` зовут, когда какое-нибудь место ответило.
    pub fn begin(
        places: &SafePlaces,
        beside: &[PathBuf],
        wake: impl Fn() + Clone + Send + 'static,
    ) -> Self {
        let (tell, news) = channel();
        let to_search = places.to_search(beside);
        let silent = to_search.len();
        let files: BTreeSet<_> = beside.iter().chain(&places.recent).cloned().collect();
        for place in to_search {
            let end = TellsTheEnd {
                tell: tell.clone(),
                wake: wake.clone(),
            };
            let files = files.clone();
            let searching = std::thread::Builder::new()
                .name("copies-search".to_owned())
                .spawn(move || place.search(&files, &end.tell));
            if let Err(error) = searching {
                say(format_args!("Copies were not looked for: {error}"));
            }
        }
        Self {
            news,
            silent,
            found: Vec::new(),
            told: Vec::new(),
            patience: places.places_answer_within,
        }
    }

    /// Ждёт все места, но не дольше их срока, и отдаёт то, что нашлось. Остальное отдаст [`Self::late`].
    pub fn in_time(&mut self) -> LeftOver {
        let until = Instant::now() + self.patience;
        let mut fresh = Fresh::default();
        while self.silent > 0 {
            let left = until.saturating_duration_since(Instant::now());
            match self.news.recv_timeout(left) {
                Ok(news) => self.hear(news, &mut fresh),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        self.offer(fresh)
    }

    /// То, что ответило с прошлого раза. Не ждёт.
    pub fn late(&mut self) -> LeftOver {
        let mut fresh = Fresh::default();
        while let Ok(news) = self.news.try_recv() {
            self.hear(news, &mut fresh);
        }
        self.offer(fresh)
    }

    /// Ответили ли все места.
    pub const fn is_over(&self) -> bool {
        self.silent == 0
    }

    /// Сколько мест молчит до сих пор.
    pub const fn silent(&self) -> usize {
        self.silent
    }

    fn hear(&mut self, news: News, fresh: &mut Fresh) {
        match news {
            News::Copy(found) => fresh.copies.push(found),
            News::Lost(note, lost) => fresh.lost.push((note, lost)),
            News::Told(copy) => self.told.push(copy),
            News::Over => self.silent -= 1,
        }
    }

    fn offer(&mut self, fresh: Fresh) -> LeftOver {
        let Fresh { copies, mut lost } = fresh;
        let fresh = copies.len();
        self.found.splice(0..0, copies);
        let is_spare = |found: &Found| {
            let mut all = self.found.iter();
            all.any(|other| found.is_spare_beside(other))
        };
        let fresh = self.found[..fresh].iter();
        let fresh = fresh.filter(|found| !found.is_held && !self.told.contains(&found.copy));
        let mut offered: Vec<_> = fresh.filter(|found| !is_spare(found)).collect();
        offered.sort_unstable_by_key(|found| Reverse(found.age()));
        offered.dedup_by_key(|found| &found.copy.path);
        // Работа нашлась в копии — ничего не пропало.
        let is_found = |mark: &WorkMark| self.found.iter().any(|found| found.marks.cover(mark));
        lost.retain(|(_, lost)| !lost.marks.own().is_some_and(|mark| is_found(&mark)));
        LeftOver {
            copies: offered.into_iter().map(Found::offered).collect(),
            lost,
        }
    }
}

#[derive(Default)]
struct Fresh {
    copies: Vec<Found>,
    lost: Vec<(PathBuf, Lost)>,
}

impl Place {
    fn search(&self, files: &BTreeSet<PathBuf>, tell: &Sender<News>) {
        let Ok(names) = self.names() else {
            return;
        };
        // Каждую отдают сразу: на следующей диск может и зависнуть.
        for copy in self.copies_among(&names) {
            if let Some(found) = self.untold(copy, files) {
                let _ = tell.send(News::Copy(found));
            }
        }
        if self.kind != Kind::BesideProject {
            for name in names.iter().filter(|name| name.ends_with(TOLD)) {
                if let Some(copy) = told_at(&self.folder.join(name)) {
                    let _ = tell.send(News::Told(copy));
                }
            }
            for name in names.iter().filter(|name| name.ends_with(LOST)) {
                if let Some((note, lost)) =
                    lost_at(self.folder.join(name), files, self.files_answer_within)
                {
                    let _ = tell.send(News::Lost(note, lost));
                }
            }
        }
        for copy in self.copies_among(&names) {
            // Убитая программа могла оставить место, которое заняла и не успела заполнить.
            sweep(&copy);
            if Note::discarded_for(&copy).is_some_and(|age| age > self.keeps_discarded_for) {
                remove_discarded(&copy);
            }
        }
    }

    #[cfg(not(test))]
    const fn skips_open(&self) -> bool {
        true
    }

    #[cfg(test)]
    const fn skips_open(&self) -> bool {
        !self.offers_open
    }

    /// Имена всего, что здесь лежит. Чужой папке не верят.
    fn names(&self) -> io::Result<BTreeSet<String>> {
        if !self.is_trusted() {
            return Ok(BTreeSet::new());
        }
        let entries = fs::read_dir(&self.folder)?;
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        Ok(names.collect())
    }

    /// Файлы, которые могли бы быть копиями: о которых есть записка, а в своих папках и все проекты подряд. Записка могла и пропасть, а кроме копий
    /// здесь ничего не держат.
    fn copies_among<'a>(
        &'a self,
        names: &'a BTreeSet<String>,
    ) -> impl Iterator<Item = PathBuf> + 'a {
        let noted = names.iter().filter_map(|name| about_whom(name, NOTE));
        let is_ours = self.kind != Kind::BesideProject;
        let projects = names.iter().map(String::as_str);
        let projects = projects.filter(move |name| {
            is_ours && !name.starts_with('.') && is_project_name(Path::new(name))
        });
        let all: BTreeSet<_> = noted.chain(projects).collect();
        all.into_iter().map(|name| self.folder.join(name))
    }

    /// Стоит ли спросить о том, что здесь лежит. Под именем копии может лежать уже и другой проект: чтобы это узнать, читают его целиком.
    fn untold(&self, path: PathBuf, files: &BTreeSet<PathBuf>) -> Option<Found> {
        // Копию могли и убрать.
        let written_at = fs::metadata(&path).ok()?.modified().ok()?;
        let note = Note::of(&path);
        if note.as_ref().is_some_and(Note::is_told) {
            return None;
        }
        let print = FilePrint::on_disk(&path).ok()??;
        let note = note.filter(|note| note.is_about(print));
        // Рядом с проектами человека обычный проект лежит на своём месте. А среди копий — нет: записка к нему пропала.
        if note.is_none() && (self.kind == Kind::BesideProject || print == FilePrint::of(&[])) {
            return None;
        }
        // Та, что открыта в соседнем окне, уже нашла человека. А в той, которую держит живое окно, лежит работа, с которой в нём сидят прямо сейчас.
        let is_held = self.skips_open() && is_open(&path);
        if let Some(note) = &note
            && let Some(mark) = note.mark()
            && is_in_a_file(
                note.former.iter().chain(files),
                mark,
                self.files_answer_within,
            )
        {
            return None;
        }
        Some(Found {
            written_at,
            copy: LeftCopy { path, print },
            marks: note.map(|note| note.marks).unwrap_or_default(),
            is_held,
        })
    }
}

/// О каком файле сосед с таким именем и окончанием.
fn about_whom<'a>(name: &'a str, ending: &str) -> Option<&'a str> {
    name.strip_prefix('.')?.strip_suffix(ending)
}

fn is_open(copy: &Path) -> bool {
    matches!(FileLock::take(copy), Err(NoLock::Taken))
}

/// Лежит ли вся работа до `mark` в одном из этих файлов. Спрашивают их все разом: диски у них разные, и любой мог зависнуть.
fn is_in_a_file<'a>(
    files: impl Iterator<Item = &'a PathBuf>,
    mark: WorkMark,
    patience: Duration,
) -> bool {
    let files: BTreeSet<_> = files.cloned().collect();
    let (tell, told) = channel();
    for file in files {
        let tell = tell.clone();
        let asking = std::thread::Builder::new()
            .name("copies-search".to_owned())
            .spawn(move || {
                // Ответа могли уже и не дождаться.
                let _ = tell.send(file_covers(&file, &mark));
            });
        if let Err(error) = asking {
            say(format_args!("A file was not asked about a copy: {error}"));
        }
    }
    drop(tell);
    let until = Instant::now() + patience;
    let left = || until.saturating_duration_since(Instant::now());
    std::iter::from_fn(|| told.recv_timeout(left()).ok()).any(|is_there| is_there)
}

/// Копия, о которой записали здесь. Её уже нет или она другая — записка отслужила.
fn told_at(note: &Path) -> Option<LeftCopy> {
    let copy: LeftCopy = serde_json::from_slice(&fs::read(note).ok()?).ok()?;
    match FilePrint::on_disk(&copy.path) {
        Ok(found) if found != Some(copy.print) => {
            // Не убралась — не беда: без своей копии она ничего не значит.
            let _ = fs::remove_file(note);
            None
        }
        Ok(_) | Err(_) => Some(copy),
    }
}

/// Записка о пропавшей работе. Компьютер не перезагружали и копия на месте, или работа уже в файле — пропажи никакой нет, и записка ни к чему.
fn lost_at(
    note: PathBuf,
    files: &BTreeSet<PathBuf>,
    patience: Duration,
) -> Option<(PathBuf, Lost)> {
    let lost = Lost::at(&note)?;
    let is_here = lost.copy.as_ref().is_some_and(|copy| copy.exists());
    let is_in_file = || {
        let mark = lost.marks.own();
        mark.is_some_and(|mark| is_in_a_file(files.iter(), mark, patience))
    };
    if is_here || is_in_file() {
        SafePlaces::forget_or_tell(&note, &lost);
        return None;
    }
    Some((note, lost))
}

/// Срок вышел: копия работы, от которой человек отказался, больше не нужна. Открытую, поправленную и чужую на её месте не трогают.
fn remove_discarded(copy: &Path) {
    let Ok(_lock) = FileLock::take(copy) else {
        return;
    };
    let is_ours = Note::of(copy).is_some_and(|note| {
        let found = FilePrint::on_disk(copy).ok().flatten();
        found.is_some_and(|found| note.is_about(found))
    });
    if !is_ours {
        return;
    }
    match fs::remove_file(copy) {
        Ok(()) => Note::forget(copy),
        Err(error) => say(format_args!("{} stays: {error}", copy.display())),
    }
}

/// Убирает то, что осталось от недописанной копии: пустой файл под её именем и записку, за которой ничего нет.
fn sweep(copy: &Path) {
    // `None` — здесь лежит работа, или не узнать, что лежит.
    let blank = || match fs::metadata(copy) {
        Ok(file) => (file.is_file() && file.len() == 0).then_some(true),
        Err(error) => (error.kind() == ErrorKind::NotFound).then_some(false),
    };
    // Замок берут, только когда и правда есть что убирать: занятой на этот миг копия показалась бы и соседнему окну. А пишут её прямо сейчас — она
    // занята.
    if blank().is_none() {
        return;
    }
    let Ok(_lock) = FileLock::take(copy) else {
        return;
    };
    let is_gone = match blank() {
        Some(true) => fs::remove_file(copy).is_ok(),
        Some(false) => true,
        None => false,
    };
    if is_gone {
        Note::forget(copy);
    }
}
