//! Поиск работы, которая осталась от прошлых запусков.
//!
//! Каждое место смотрит свой поток, и ждут каждое само по себе: одна зависшая папка чужих копий не прячет. Ответило новое место — картина целиком считается заново,
//! поэтому старая копия, найденная первой, свежую не заслонит.
//!
//! Предлагают не всё, что лежит. Копию, вся работа которой уже есть в файле проекта или в другой копии, поновее, открывать незачем: человек
//! получил бы старое поверх нового. О той, о которой человек уже ответил, не спрашивают. А сомневаются — предлагают, и сомнение называют ([`Doubt`]).
#[cfg(test)]
use super::Step;
use super::{
    Kind, LOST, LeftCopy, Lost, Place, SafePlaces,
    answers::{Answer, answers_in},
    asked_files::{Reads, any_file, ask, ask_to_the_end},
    destinations::{Destination, destinations_in},
    folders::folders_in,
    old_note,
    sweep::Rest,
};
use crate::{
    project_file::{FileSays, WorkMarks, file_covers},
    session::project::copies::{Contents, Identity},
    terminal::say,
};
use document::disk;
use document::file_lock::{FileLock, NoLock};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    time::{Duration, Instant, SystemTime},
};

/// Сколько окно ждёт каждого места, где могла остаться копия, и файлов, в которых её работа могла уже лежать. Не настройка: исправный диск отвечает за миллисекунды, а с мёртвым окно не
/// должно не открыться. Чего не дождались, предложат, когда оно ответит, а о чём не узнали, скажут в самом вопросе.
pub(super) const PLACES_ANSWER_WITHIN: Duration = Duration::from_millis(500);

/// Сколько ждать файлов там, где человека не спрашивают, а копию без ответа просто оставляют. Не настройка: прочесть надо первые строки, и исправный диск успевает за миллисекунды.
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
    pub doubt: Doubt,
}

/// Чего о копии узнать не удалось. Предложить её это не мешает, а молчать об этом нельзя: человек открыл бы старое вместо сохранённого.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Doubt {
    /// Файлы, в которых эта работа, возможно, уже лежит: они молчат или не читаются.
    pub files: Vec<PathBuf>,
    /// Записка из личной папки или отметки самой копии не прочлись: возможно, от этой работы уже отказались или записали её в другое место.
    pub has_unread_note: bool,
}

impl Doubt {
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty() && !self.has_unread_note
    }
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
    tells: Tells,
    /// Файлы, в которых могла лежать работа любой копии: недавние проекты и те, где сеанс уже побывал.
    files: BTreeSet<PathBuf>,
    /// Места, куда работу записывали впервые: о них знают только личные папки.
    destinations: Vec<Destination>,
    /// Места, которые ещё не ответили.
    silent: Vec<PathBuf>,
    found: Vec<Found>,
    answers: Vec<Answer>,
    /// Ответы и места записи, которые не прочлись: какой из копий они касались, неизвестно.
    unread_notes: Vec<PathBuf>,
    lost: Vec<(PathBuf, Lost)>,
    /// Что не прочлось: место, копия в нём или запись о папке. Там могла найтись и работа поновее.
    unread: Vec<PathBuf>,
    patience: Duration,
}

/// Кому рассказывают те, кто ищет.
#[derive(Clone)]
struct Tells {
    news: Sender<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl fmt::Debug for Tells {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Tells")
    }
}

impl Tells {
    fn tell(&self, news: News) {
        // Слушать перестали — рассказывать некому.
        let _ = self.news.send(news);
    }
}

#[derive(Debug)]
enum News {
    /// Осматривают ещё одно место: о папке, где оставили копию, узнают только из личной.
    Begins(PathBuf),
    Copy(Found),
    /// Копию дочитали до конца.
    Reads(PathBuf, Reads),
    /// Файл `file` ответил, есть ли в нём работа копии.
    Said {
        copy: PathBuf,
        file: PathBuf,
        says: FileSays,
    },
    Lost(PathBuf, Lost),
    Answer(Answer),
    UnreadNote(PathBuf),
    Destination(Destination),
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
    /// Файл, где проект жил.
    former: Option<PathBuf>,
    /// Её держит живое окно. Спрашивать о ней нечего, а прежние копии той же работы лишние и при ней.
    is_held: bool,
    /// Лежит ли она там, где её положили.
    is_at_home: bool,
    /// Цела ли она до конца. По одному началу прежних копий не прячут: за ним бывает и испорченное, а целой осталась бы как раз прежняя.
    inside: Inside,
    /// Отметки её не разобрались: что с этой работой стало потом, неизвестно.
    is_unmarked: bool,
    /// Файлы, которых о ней спросили. `None` — ещё молчит.
    asked: BTreeMap<PathBuf, Option<FileSays>>,
}

/// Дочитали ли копию до конца. Она бывает велика, поэтому читают её, только когда без этого не решить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inside {
    NotAsked,
    Asked,
    Whole,
}

impl Found {
    /// Есть ли вся её работа и в `other`. Лежит в обеих одно и то же — лишняя та, что старше.
    fn is_spare_beside(&self, other: &Self) -> bool {
        (other.inside == Inside::Whole || other.is_held) && self.would_be_spare_beside(other)
    }

    /// То же, если верить её началу.
    fn would_be_spare_beside(&self, other: &Self) -> bool {
        other.work.cover_all(&self.work)
            && (!self.work.cover_all(&other.work) || self.rank() < other.rank())
    }

    /// Из двух одинаковых предлагают ту, что лежит на своём месте: за другой, возможно, присматривает сам человек.
    fn rank(&self) -> (bool, (SystemTime, &Path)) {
        (self.is_at_home, self.age())
    }

    fn is_in_a_file(&self) -> bool {
        self.asked
            .values()
            .any(|says| *says == Some(FileSays::Holds))
    }

    /// Ждут ли ещё файла, от которого зависит, спрашивать ли о ней.
    fn waits_for_files(&self) -> bool {
        !self.is_held && !self.is_in_a_file() && self.asked.values().any(Option::is_none)
    }

    fn offered(&self, has_unread_note: bool) -> Offered {
        let unsure = self
            .asked
            .iter()
            .filter(|(_, says)| matches!(says, None | Some(FileSays::Unread)));
        Offered {
            copy: self.copy.clone(),
            work: self.work.clone(),
            kept_at: self.written_at,
            doubt: Doubt {
                files: unsure.map(|(file, _)| file.clone()).collect(),
                has_unread_note: has_unread_note || self.is_unmarked,
            },
        }
    }

    fn age(&self) -> (SystemTime, &Path) {
        (self.written_at, &self.copy.path)
    }
}

/// Рассказывает о конце, даже если поиск упал посреди места.
struct TellsTheEnd {
    tells: Tells,
    folder: PathBuf,
    looked: Looked,
}

impl Drop for TellsTheEnd {
    fn drop(&mut self) {
        let folder = std::mem::take(&mut self.folder);
        self.tells.tell(News::Over(folder, self.looked));
        (self.tells.wake)();
    }
}

impl Search {
    /// `beside` — файлы, рядом с которыми тоже стоит посмотреть. `wake` зовут, когда какое-нибудь место или файл ответили.
    ///
    /// Место, которое ответило, его же поток потом и прибирает: ждать уборки некому.
    pub fn begin(
        places: &SafePlaces,
        beside: &[PathBuf],
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let (tell, news) = channel();
        let tells = Tells {
            news: tell,
            wake: Arc::new(wake),
        };
        let files: BTreeSet<_> = beside.iter().chain(&places.recent).cloned().collect();
        let rest = Rest::default();
        let arrives = {
            let (rest, tells) = (rest.clone(), tells.clone());
            move |place: &Place| {
                let folder = place.folder.clone();
                tells.tell(News::Begins(folder.clone()));
                rest.begins();
                TellsTheEnd {
                    tells: tells.clone(),
                    folder,
                    looked: Looked::CutShort,
                }
            }
        };
        let (tidied, known) = (places.clone(), files.clone());
        places.tour(beside, arrives, move |place, mut end| {
            place.search(&known, &end.tells);
            end.looked = Looked::Whole;
            drop(end);
            place.tidies_up(&tidied, &known, &rest);
        });
        let mut search = Self {
            news,
            tells,
            files,
            destinations: Vec::new(),
            silent: Vec::new(),
            found: Vec::new(),
            answers: Vec::new(),
            unread_notes: Vec::new(),
            lost: Vec::new(),
            unread: Vec::new(),
            patience: places.places_answer_within,
        };
        // О первых местах уже рассказали: без них поиск показался бы законченным.
        search.hear_all();
        search
    }

    /// Ждёт все места и файлы, но не дольше их срока, и отдаёт то, что нашлось.
    pub fn in_time(&mut self) -> LeftOver {
        self.waits(self.patience)
    }

    /// То же, а срок свой.
    pub fn waits(&mut self, patience: Duration) -> LeftOver {
        let until = Instant::now() + patience;
        while !self.is_over() {
            let left = until.saturating_duration_since(Instant::now());
            // Рассказать обо всём обязаны: замолчать может только диск.
            let Ok(news) = self.news.recv_timeout(left) else {
                break;
            };
            self.hear(news);
        }
        self.offers()
    }

    /// Всё, о чём стоит спросить, насколько известно сейчас. Не ждёт. `None` — с прошлого раза никто ничего не сказал.
    pub fn so_far(&mut self) -> Option<LeftOver> {
        self.hear_all().then(|| self.offers())
    }

    /// Ответили ли все: и места, и файлы, от которых зависит, о чём спрашивать.
    pub fn is_over(&self) -> bool {
        let is_read = |found: &Found| found.inside == Inside::Asked;
        let waits = |found: &Found| found.waits_for_files() || is_read(found);
        self.silent.is_empty() && !self.found.iter().any(waits)
    }

    /// Сколько мест молчит до сих пор.
    pub const fn silent(&self) -> usize {
        self.silent.len()
    }

    /// Что ответило, но не прочлось.
    pub fn unread(&self) -> &[PathBuf] {
        &self.unread
    }

    /// Сколько всего осталось неизвестным: молчащие места и файлы, непрочитанные копии и ответы.
    pub fn unknown(&self) -> usize {
        let mut files = BTreeSet::new();
        for found in self.found.iter().filter(|found| !found.is_in_a_file()) {
            files.extend(found.offered(false).doubt.files);
        }
        self.silent.len() + self.unread.len() + self.unread_notes.len() + files.len()
    }

    /// Сказали ли что-нибудь.
    fn hear_all(&mut self) -> bool {
        let mut has_heard = false;
        loop {
            match self.news.try_recv() {
                Ok(news) => self.hear(news),
                // Один конец поиск держит и сам, так что закрытым его не увидеть. А кто упал посреди места, скажет `TellsTheEnd`.
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return has_heard,
            }
            has_heard = true;
        }
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Begins(folder) => self.silent.push(folder),
            News::Copy(found) => {
                self.found.push(found);
                self.ask_files_about(self.found.len() - 1);
                self.read_those_that_hide_others();
            }
            News::Reads(copy, Reads::Whole) => {
                let all = self.found.iter_mut();
                all.filter(|found| found.copy.path == copy)
                    .for_each(|found| found.inside = Inside::Whole);
            }
            News::Reads(copy, reads) => {
                self.found.retain(|found| found.copy.path != copy);
                if reads == Reads::NotWhole {
                    say(format_args!(
                        "{} was not read to the end: the former copy is offered",
                        copy.display()
                    ));
                    self.unread.push(copy);
                }
            }
            News::Said { copy, file, says } => {
                for found in self
                    .found
                    .iter_mut()
                    .filter(|found| found.copy.path == copy)
                {
                    if let Some(asked) = found.asked.get_mut(&file) {
                        *asked = Some(says);
                    }
                }
            }
            News::Lost(note, lost) => self.lost.push((note, lost)),
            News::Answer(answer) => self.answers.push(answer),
            News::UnreadNote(path) => self.unread_notes.push(path),
            News::Destination(destination) => {
                self.destinations.push(destination);
                (0..self.found.len()).for_each(|copy| self.ask_files_about(copy));
            }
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

    /// Дочитывает до конца те копии, из-за которых промолчали бы о других.
    fn read_those_that_hide_others(&mut self) {
        let hides = |own: &Found| {
            let mut others = self.found.iter();
            others.any(|other| other.copy.path != own.copy.path && other.would_be_spare_beside(own))
        };
        let is_needed = |own: &Found| own.inside == Inside::NotAsked && !own.is_held && hides(own);
        let needed: Vec<_> = self.found.iter().map(is_needed).collect();
        for (found, is_needed) in self.found.iter_mut().zip(needed) {
            if is_needed {
                found.inside = Inside::Asked;
                let (tells, copy) = (self.tells.clone(), found.copy.path.clone());
                ask_to_the_end(copy.clone(), move |reads| {
                    tells.tell(News::Reads(copy, reads));
                    (tells.wake)();
                });
            }
        }
    }

    /// Спрашивает о копии файлы, которых о ней ещё не спросили. Самого проекта для этого не читают, пока отметки не совпали: хватает первых строк.
    fn ask_files_about(&mut self, copy: usize) {
        let found = &mut self.found[copy];
        let Some(mark) = found.work.own() else {
            return;
        };
        let named = self.destinations.iter();
        let named = named.filter(|named| named.is_about(&found.work));
        let files = found.former.iter().chain(&self.files);
        let files: Vec<_> = files
            .chain(named.map(|named| &named.file))
            .cloned()
            .collect();
        for file in files {
            if found.asked.contains_key(&file) {
                continue;
            }
            found.asked.insert(file.clone(), None);
            let (tells, copy) = (self.tells.clone(), found.copy.path.clone());
            ask(file.clone(), mark, move |says| {
                tells.tell(News::Said { copy, file, says });
                (tells.wake)();
            });
        }
    }

    fn offers(&self) -> LeftOver {
        let is_answered = |found: &Found| {
            let mut answers = self.answers.iter();
            answers.any(|answer| answer.covers(&found.work))
        };
        let is_spare = |found: &Found| {
            let mut all = self.found.iter();
            found.is_in_a_file() || all.any(|other| found.is_spare_beside(other))
        };
        let wanted = |found: &&Found| !found.is_held && !is_answered(found) && !is_spare(found);
        let mut offered: Vec<_> = self.found.iter().filter(wanted).collect();
        // Работы здесь разные, и друг друга они не старше и не новее: человеку показывают сперва ту, что свежее по часам.
        offered.sort_unstable_by_key(|found| Reverse(found.age()));
        offered.dedup_by_key(|found| &found.copy.path);
        let has_unread_note = !self.unread_notes.is_empty();
        // Работа нашлась в копии — ничего не пропало.
        let is_found = |lost: &Lost| {
            let mut all = self.found.iter();
            all.any(|found| found.work.cover_all(&lost.marks))
        };
        let lost = self.lost.iter().filter(|(_, lost)| !is_found(lost));
        LeftOver {
            copies: offered
                .into_iter()
                .map(|found| found.offered(has_unread_note))
                .collect(),
            lost: lost.cloned().collect(),
        }
    }
}

impl Place {
    fn search(&self, files: &BTreeSet<PathBuf>, tells: &Tells) {
        #[cfg(test)]
        if self.disk.comes_to(Step::Search, &self.folder).is_err() {
            return;
        }
        let unread = |path: &Path| {
            say(format_args!(
                "{} was not read: a copy may be there",
                path.display()
            ));
            tells.tell(News::Unread(path.to_owned()));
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
                    if let Some(found) = self.untold(copy, known) {
                        tells.tell(News::Copy(found));
                    }
                }
                // В личной папке чужого не бывает. А в своей человек распоряжается копией сам.
                Contents::Moved(known) if self.kind != Kind::BesideProject => {
                    if let Some(found) = self.untold(copy, known) {
                        let is_at_home = false;
                        tells.tell(News::Copy(Found {
                            is_at_home,
                            ..found
                        }));
                    }
                }
                Contents::Moved(_) | Contents::NotACopy => {}
                Contents::Unknown => unread(&copy),
            }
        }
        if self.kind == Kind::BesideProject {
            return;
        }
        self.tell_notes(tells, unread);
        for name in names.iter().filter(|name| name.ends_with(LOST)) {
            let note = self.folder.join(name);
            match Lost::at(&note) {
                Ok(Some(lost)) if self.is_still_lost(&note, &lost, files) => {
                    tells.tell(News::Lost(note, lost));
                }
                Ok(_) => {}
                Err(old_note::UnreadNote) => unread(&note),
            }
        }
    }

    /// Рассказывает, что записано в личном месте: ответы человека, папки с копиями и места, куда работу записывали.
    fn tell_notes(&self, tells: &Tells, unread: impl Fn(&Path)) {
        folders_in(&self.folder)
            .unread()
            .for_each(|record| unread(record));
        let (answers, destinations) = (answers_in(&self.folder), destinations_in(&self.folder));
        for path in answers.unread().chain(destinations.unread()) {
            tells.tell(News::UnreadNote(path.clone()));
        }
        for (_, answer) in answers.known {
            tells.tell(News::Answer(answer));
        }
        for (_, destination) in destinations.known {
            tells.tell(News::Destination(destination));
        }
    }

    /// Пропало ли это до сих пор. Работа нашлась — записка своё отслужила.
    fn is_still_lost(&self, note: &Path, lost: &Lost, files: &BTreeSet<PathBuf>) -> bool {
        let is_here = lost
            .copy
            .as_ref()
            .is_some_and(|copy| disk::exists(copy).unwrap_or(false));
        let is_in_file = || {
            lost.marks.own().is_some_and(|mark| {
                any_file(
                    files.iter().cloned(),
                    self.files_answer_within,
                    move |file| file_covers(file, &mark),
                )
            })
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

    /// Стоит ли спросить о том, что здесь лежит, если её работы нет ни в одном файле: о файлах спросят потом, и каждого отдельно.
    fn untold(&self, path: PathBuf, known: Identity) -> Option<Found> {
        if known.former_answer.is_some() {
            return None;
        }
        let written_at = match disk::metadata(&path).and_then(|file| file.modified()) {
            Ok(written_at) => written_at,
            // Копию только что убрали.
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            // Диск времени не назвал, а работа здесь есть. Молчать о ней из-за часов нельзя.
            Err(_) => self.now(),
        };
        let mark = known.work.own()?;
        Some(Found {
            inside: Inside::NotAsked,
            is_unmarked: known.is_unmarked,
            written_at,
            // Та, что открыта в соседнем окне, уже нашла человека. А в той, которую держит живое окно, лежит работа, с которой в нём сидят прямо сейчас.
            is_held: self.skips_open() && is_open(&path),
            is_at_home: true,
            copy: LeftCopy { path, work: mark },
            work: known.work,
            former: known.former,
            asked: BTreeMap::new(),
        })
    }
}

fn is_open(copy: &Path) -> bool {
    matches!(FileLock::take(copy), Err(NoLock::Taken))
}
