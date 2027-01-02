//! Поиск работы, которая осталась от прошлых запусков.
//!
//! Каждое место смотрит свой поток, и ждут каждое само по себе: одна зависшая папка чужих копий не прячет. Ответило новое место — картина целиком считается заново,
//! поэтому старая копия, найденная первой, свежую не заслонит.
//!
//! Предлагают не всё, что лежит. Копию, вся работа которой уже есть в файле проекта или в другой копии, поновее, открывать незачем: человек
//! получил бы старое поверх нового. О той, о которой человек уже ответил, не спрашивают. А сомневаются — предлагают.
#[cfg(test)]
use super::Step;
use super::{
    Kind, LOST, LeftCopy, Lost, Place, SafePlaces,
    answers::{Answer, answers_in},
    folders::folders_in,
    old_note::UnreadNote,
    sweep::Rest,
};
use crate::{
    project_file::{WorkMark, WorkMarks, file_covers},
    session::project::copies::{Contents, Identity},
    terminal::say,
};
use document::file_lock::{FileLock, NoLock};
use std::{
    cmp::Reverse,
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel},
    time::{Duration, Instant, SystemTime},
};

/// Сколько окно ждёт каждого места, где могла остаться копия. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не должно не
/// открыться. Чего не дождались, предложат, когда оно ответит.
pub(super) const PLACES_ANSWER_WITHIN: Duration = Duration::from_millis(500);

/// Сколько ждать файлов, в которых работа копии могла уже лежать. Не настройка: прочесть надо первые строки, и исправный диск успевает за
/// миллисекунды. Не ответил — копию предложат, даже если она и лишняя.
pub(super) const FILES_ANSWER_WITHIN: Duration = Duration::from_millis(250);

/// Что осталось от прошлых запусков и о чём человеку ещё не сказали.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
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
    /// Вся работа, которая в ней лежит.
    pub work: WorkMarks,
    /// Когда эту работу сберегли. Для человека: которая новее, решают не часы.
    pub kept_at: SystemTime,
}

impl LeftOver {
    pub const fn is_empty(&self) -> bool {
        self.copies.is_empty() && self.lost.is_empty()
    }

    /// Вопрос уже на экране, и под рукой он не меняется: остаётся то, о чём спросили. Но нашлась работа новее предложенной — место той занимает она, а
    /// пришёл ответ, что спрашивать не о чем, — и вопроса нет. Отдаёт остальное, что есть в `now`: об этом спросят отдельно.
    #[must_use]
    pub fn follow(&mut self, now: Self) -> Self {
        let (asked, later) = now.copies.into_iter().partition(|found| {
            let mut asked = self.copies.iter();
            asked.any(|asked| found.copy == asked.copy || found.work.cover_all(&asked.work))
        });
        let (told, untold) = now
            .lost
            .into_iter()
            .partition(|found| self.lost.contains(found));
        *self = Self {
            copies: asked,
            lost: told,
        };
        Self {
            copies: later,
            lost: untold,
        }
    }
}

/// Поиск, который идёт.
#[derive(Debug)]
pub struct Search {
    news: Receiver<News>,
    /// Места, которые ещё не ответили.
    silent: Vec<PathBuf>,
    found: Vec<Found>,
    answers: Vec<Answer>,
    lost: Vec<(PathBuf, Lost)>,
    /// Что не прочлось: место, копия в нём или запись о папке. Там могла найтись и работа поновее.
    unread: Vec<PathBuf>,
    patience: Duration,
}

#[derive(Debug)]
enum News {
    /// Осматривают ещё одно место: о папке, где оставили копию, узнают только из личной.
    Begins(PathBuf),
    Copy(Found),
    Lost(PathBuf, Lost),
    Answer(Answer),
    Unread(PathBuf),
    /// Место осмотрено.
    Over(PathBuf, Looked),
}

/// Чем кончился осмотр места.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Looked {
    Whole,
    /// Тот, кто смотрел, упал или вовсе не начал: чего в этом месте не увидели, неизвестно.
    CutShort,
}

/// Копия, которую нашли.
#[derive(Debug, Clone)]
struct Found {
    written_at: SystemTime,
    copy: LeftCopy,
    work: WorkMarks,
    /// Её держит живое окно. Спрашивать о ней нечего, а прежние копии той же работы лишние и при ней.
    is_held: bool,
}

impl Found {
    /// Есть ли вся её работа и в `other`. Лежит в обеих одно и то же — лишняя та, что старше.
    fn is_spare_beside(&self, other: &Self) -> bool {
        other.work.cover_all(&self.work)
            && (!self.work.cover_all(&other.work) || self.age() < other.age())
    }

    fn offered(&self) -> Offered {
        Offered {
            copy: self.copy.clone(),
            work: self.work.clone(),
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
    folder: PathBuf,
    looked: Looked,
}

impl<Wake: Fn()> Drop for TellsTheEnd<Wake> {
    fn drop(&mut self) {
        // Слушать перестали — рассказывать некому.
        let folder = std::mem::take(&mut self.folder);
        let _ = self.tell.send(News::Over(folder, self.looked));
        (self.wake)();
    }
}

impl Search {
    /// `beside` — файлы, рядом с которыми тоже стоит посмотреть. `wake` зовут, когда какое-нибудь место ответило.
    ///
    /// Место, которое ответило, его же поток потом и прибирает: ждать уборки некому.
    pub fn begin(
        places: &SafePlaces,
        beside: &[PathBuf],
        wake: impl Fn() + Clone + Send + Sync + 'static,
    ) -> Self {
        let (tell, news) = channel();
        let files: BTreeSet<_> = beside.iter().chain(&places.recent).cloned().collect();
        let rest = Rest::default();
        let arrives = {
            let rest = rest.clone();
            move |place: &Place| {
                let folder = place.folder.clone();
                let _ = tell.send(News::Begins(folder.clone()));
                rest.begins();
                TellsTheEnd {
                    tell: tell.clone(),
                    wake: wake.clone(),
                    folder,
                    looked: Looked::CutShort,
                }
            }
        };
        let tidied = places.clone();
        places.tour(beside, arrives, move |place, mut end| {
            place.search(&files, &end.tell);
            end.looked = Looked::Whole;
            drop(end);
            place.tidies_up(&tidied, &files, &rest);
        });
        let mut search = Self {
            news,
            silent: Vec::new(),
            found: Vec::new(),
            answers: Vec::new(),
            lost: Vec::new(),
            unread: Vec::new(),
            patience: places.places_answer_within,
        };
        // О первых местах уже рассказали: без них поиск показался бы законченным.
        search.hear_all();
        search
    }

    /// Ждёт все места, но не дольше их срока, и отдаёт то, что нашлось.
    pub fn in_time(&mut self) -> LeftOver {
        self.waits(self.patience)
    }

    /// То же, а срок свой.
    pub fn waits(&mut self, patience: Duration) -> LeftOver {
        let until = Instant::now() + patience;
        while !self.silent.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            match self.news.recv_timeout(left) {
                Ok(news) => self.hear(news),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => self.nobody_will_tell(),
            }
        }
        self.offers()
    }

    /// Всё, о чём стоит спросить, насколько известно сейчас. Не ждёт. `None` — с прошлого раза никто ничего не сказал.
    pub fn so_far(&mut self) -> Option<LeftOver> {
        self.hear_all().then(|| self.offers())
    }

    /// Ответили ли все места.
    pub const fn is_over(&self) -> bool {
        self.silent.is_empty()
    }

    /// Сколько мест молчит до сих пор.
    pub const fn silent(&self) -> usize {
        self.silent.len()
    }

    /// Что ответило, но не прочлось.
    pub fn unread(&self) -> &[PathBuf] {
        &self.unread
    }

    /// Сказали ли что-нибудь.
    fn hear_all(&mut self) -> bool {
        let mut has_heard = false;
        loop {
            match self.news.try_recv() {
                Ok(news) => self.hear(news),
                Err(TryRecvError::Empty) => return has_heard,
                // Так кончается и удачный поиск: тогда молчать уже некому.
                Err(TryRecvError::Disconnected) => {
                    has_heard |= !self.silent.is_empty();
                    self.nobody_will_tell();
                    return has_heard;
                }
            }
            has_heard = true;
        }
    }

    /// Говорить больше некому, а эти места так и не ответили. Ждать их нечего, и «копий там нет» из этого не следует.
    fn nobody_will_tell(&mut self) {
        self.unread.append(&mut self.silent);
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Begins(folder) => self.silent.push(folder),
            News::Copy(found) => self.found.push(found),
            News::Lost(note, lost) => self.lost.push((note, lost)),
            News::Answer(answer) => self.answers.push(answer),
            News::Unread(path) => self.unread.push(path),
            News::Over(folder, looked) => {
                if let Some(at) = self.silent.iter().position(|silent| *silent == folder) {
                    self.silent.swap_remove(at);
                }
                if looked == Looked::CutShort {
                    self.unread.push(folder);
                }
            }
        }
    }

    fn offers(&self) -> LeftOver {
        let is_answered = |found: &Found| {
            let mut answers = self.answers.iter();
            answers.any(|answer| answer.covers(&found.work))
        };
        let is_spare = |found: &Found| {
            let mut all = self.found.iter();
            all.any(|other| found.is_spare_beside(other))
        };
        let wanted = |found: &&Found| !found.is_held && !is_answered(found) && !is_spare(found);
        let mut offered: Vec<_> = self.found.iter().filter(wanted).collect();
        // Работы здесь разные, и друг друга они не старше и не новее: человеку показывают сперва ту, что свежее по часам.
        offered.sort_unstable_by_key(|found| Reverse(found.age()));
        offered.dedup_by_key(|found| &found.copy.path);
        // Работа нашлась в копии — ничего не пропало.
        let is_found = |lost: &Lost| {
            let mut all = self.found.iter();
            all.any(|found| found.work.cover_all(&lost.marks))
        };
        let lost = self.lost.iter().filter(|(_, lost)| !is_found(lost));
        LeftOver {
            copies: offered.into_iter().map(Found::offered).collect(),
            lost: lost.cloned().collect(),
        }
    }
}

impl Place {
    fn search(&self, files: &BTreeSet<PathBuf>, tell: &Sender<News>) {
        #[cfg(test)]
        if self.disk.comes_to(Step::Search, &self.folder).is_err() {
            return;
        }
        let unread = |path: &Path| {
            say(format_args!(
                "{} was not read: a copy may be there",
                path.display()
            ));
            let _ = tell.send(News::Unread(path.to_owned()));
        };
        let names = match self.names() {
            Ok(names) => names,
            // Копий сюда ещё не клали, или диск вынут: прочесть его нельзя, но и молчит не он.
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            Err(_) => return unread(&self.folder),
        };
        // Каждую отдают сразу: на следующей диск может и зависнуть.
        for copy in self.copies_among(&names) {
            match Contents::at(&copy) {
                Contents::Copy(known) => {
                    if let Some(found) = self.untold(copy, known, files) {
                        let _ = tell.send(News::Copy(found));
                    }
                }
                Contents::NotACopy => {}
                Contents::Unknown => unread(&copy),
            }
        }
        if self.kind == Kind::BesideProject {
            return;
        }
        folders_in(&self.folder)
            .unread
            .iter()
            .for_each(|record| unread(record));
        for (_, answer) in answers_in(&self.folder).known {
            let _ = tell.send(News::Answer(answer));
        }
        for name in names.iter().filter(|name| name.ends_with(LOST)) {
            let note = self.folder.join(name);
            match Lost::at(&note) {
                Ok(Some(lost)) if self.is_still_lost(&note, &lost, files) => {
                    let _ = tell.send(News::Lost(note, lost));
                }
                Ok(_) => {}
                Err(UnreadNote) => unread(&note),
            }
        }
    }

    /// Пропало ли это до сих пор. Работа нашлась — записка своё отслужила.
    fn is_still_lost(&self, note: &Path, lost: &Lost, files: &BTreeSet<PathBuf>) -> bool {
        let is_here = lost.copy.as_ref().is_some_and(|copy| copy.exists());
        let is_in_file = || {
            let mark = lost.marks.own();
            let patience = self.files_answer_within;
            mark.is_some_and(|mark| is_in_a_file(files.iter(), mark, patience, |_| true))
        };
        let is_found = is_here || is_in_file();
        if is_found {
            SafePlaces::forget_or_tell(note, lost);
        }
        !is_found
    }

    #[cfg(not(test))]
    const fn skips_open(&self) -> bool {
        true
    }

    #[cfg(test)]
    const fn skips_open(&self) -> bool {
        !self.offers_open
    }

    /// Стоит ли спросить о том, что здесь лежит. Самого проекта для этого не читают: хватает первых строк, сколько бы копия ни весила.
    fn untold(&self, path: PathBuf, known: Identity, files: &BTreeSet<PathBuf>) -> Option<Found> {
        if known.former_answer.is_some() {
            return None;
        }
        let written_at = match fs::metadata(&path).and_then(|file| file.modified()) {
            Ok(written_at) => written_at,
            // Копию только что убрали.
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            // Диск времени не назвал, а работа здесь есть. Молчать о ней из-за часов нельзя.
            Err(_) => self.now(),
        };
        let mark = known.work.own()?;
        // Та, что открыта в соседнем окне, уже нашла человека. А в той, которую держит живое окно, лежит работа, с которой в нём сидят прямо сейчас.
        let is_held = self.skips_open() && is_open(&path);
        let files = known.former.iter().chain(files);
        if is_in_a_file(files, mark, self.files_answer_within, |_| true) {
            return None;
        }
        Some(Found {
            written_at,
            copy: LeftCopy { path, work: mark },
            work: known.work,
            is_held,
        })
    }
}

fn is_open(copy: &Path) -> bool {
    matches!(FileLock::take(copy), Err(NoLock::Taken))
}

/// Лежит ли вся работа до `mark` в одном из этих файлов, который к тому же `suits`. Спрашивают их все разом: диски у них разные, и любой мог зависнуть.
pub(super) fn is_in_a_file<'a>(
    files: impl Iterator<Item = &'a PathBuf>,
    mark: WorkMark,
    patience: Duration,
    suits: impl Fn(&Path) -> bool + Clone + Send + 'static,
) -> bool {
    let files: BTreeSet<_> = files.cloned().collect();
    let (tell, told) = channel();
    for file in files {
        let (tell, suits) = (tell.clone(), suits.clone());
        let asking = std::thread::Builder::new()
            .name("copies-search".to_owned())
            .spawn(move || {
                // Ответа могли уже и не дождаться.
                let _ = tell.send(file_covers(&file, &mark) && suits(&file));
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
