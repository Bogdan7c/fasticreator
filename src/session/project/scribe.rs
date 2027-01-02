//! Писарь: поток, который пишет файл открытого проекта, когда попросили и когда вышел срок автосохранения.
//!
//! Срок считает он сам, а не кадр окна. Свёрнутому и закрытому другим окну рабочий стол кадров не заказывает, и всё, что ждёт
//! кадра, в нём стоит; а работа человека обязана дойти до файла и тогда. У окна и у службы писарь один и тот же.
//!
//! Он же отвечает за правило: **несохранённая работа старше срока всегда есть на диске**. Файла у проекта может ещё не быть, он может быть занят,
//! изменён снаружи или не писаться, а автосохранение человек мог и выключить. Тогда работа ложится страховочной копией в сторону, и вылет или обрыв
//! питания стоит человеку не больше одного срока. Зависший файл этому не мешает: пишет его рука ([`Hand`]), а писарь, пока её ждёт, продолжает
//! беречь.
mod fall;
mod next;
mod patience;

pub use next::NotNext;
pub use patience::{SilentDisk, ThenWhat};

use fall::Deed;
use patience::{Leaves, Watch};

use super::{
    aside::{NotSafe, PutAside},
    checking::StillThere,
    copies::{NotKept, Work},
    home::{ProjectHome, Reached, whole},
    in_time::{LOOKS_EVERY, within},
    in_turn::NextSave,
    names::Spot,
    saving::{Saving, StoreError},
};
use crate::{
    editor::AutosaveScope,
    project_file::{FileTrouble, ProjectWriter},
    saving::{Autosaving, SafetyCopies, SaveReason},
    terminal::say,
};
use kernel::{Host, ProjectTurn};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Насколько страховочная копия уступает записи в файл. Сроки у неё и автосохранения обычно одни, и без этого одну и ту же работу писали бы дважды: сперва
/// в сторону, а мгновением позже в файл. Не настройка: срок этим удлиняется на секунду, а дольше пишет только больной диск.
const AUTOSAVE_GOES_FIRST: Duration = Duration::from_secs(1);

/// Как часто писарь, пока ждёт руку, вспоминает о копиях и о том, кто просил сохранить. Не настройка: дольше этого пишет только большой проект или больной диск.
const LOOKS_UP_EVERY: Duration = Duration::from_millis(200);

/// Что рассказывает писарь. Ядро обо всём этом уже знает.
#[derive(Debug)]
pub enum Told {
    Ended(Ended),
    /// В файл проекта, который назван здесь, нельзя. Вышел срок — об одной беде говорят один раз и пробуют дальше: она может пройти сама. Спросил человек —
    /// отвечают каждый раз.
    Stuck(Spot, FileTrouble, SaveReason),
    /// Работу положили в сторону или не вышло.
    PutAside(Result<PutAside, NotKept>),
    /// Работы нет в файле, и страховочной копии не нашлось надёжного места. Словами говорят об этом один раз, а в шапке это стоит, пока место не найдётся.
    NotSafe(NotSafe),
    /// Место нашлось: работа снова в безопасности.
    SafeAgain,
    /// Сохранить просили, пока шла другая запись, и в неё вошло всё: писать больше нечего.
    AllInFile(PathBuf),
    /// Просьба дождалась своей очереди, а запись не началась.
    NotNext(NotNext),
    /// Посмотрели, лежит ли работа в своём файле.
    FileChecked(StillThere),
    /// Диск под файлом молчит дольше положенного. Работа тем временем сбережена, и сказано где.
    DiskIsSilent(SilentDisk),
}

/// Чем кончилась запись. Проект за это время могли и сменить: тогда ответ не о нынешнем.
#[derive(Debug)]
pub struct Ended {
    /// Куда писали.
    pub spot: Spot,
    /// Там проект тогда и жил. Место, которое выбрали только что, — нет.
    pub is_at_home: bool,
    pub reason: SaveReason,
    /// Дописывали один счёт номеров.
    pub is_counter: bool,
    pub stored: Result<(), StoreError>,
}

enum Job {
    Write(Box<Saving>, SaveReason),
    /// Сохранить, когда кончится нынешняя запись.
    SaveNext(Box<NextSave>),
    /// Человек спрашивает, что с файлом.
    LookAgain,
    /// Прежде чем сказать «сохранять нечего» или расстаться с проектом, смотрят, лежит ли работа в файле.
    CheckFile,
    /// То же, а нет её там — сразу и записывают: человек об этом просил, и кадра для этого не ждут.
    CheckThenSave(Box<NextSave>),
    /// Человек расстаётся со своей работой, но просит её не терять.
    PutAside,
    /// Человек включил автосохранение, выключил или поменял срок.
    NewChoice,
    /// Проверкам ждать настоящего срока некогда.
    #[cfg(test)]
    TimeIsUp,
    #[cfg(test)]
    CopyIsDue,
    /// Поток кончается, ничего не сказав.
    #[cfg(test)]
    Vanish,
}

pub struct Scribe {
    home: ProjectHome,
    /// `None` — писарь уже заканчивает.
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// Сколько дел взято и ещё не рассказано, чем они кончились.
    unfinished: Arc<AtomicUsize>,
    leaves: Leaves,
}

impl Scribe {
    /// `tell` зовут из потока писаря, и дела он в это время не делает.
    pub fn start(
        host: Host,
        home: ProjectHome,
        writer: Arc<dyn ProjectWriter>,
        tell: impl FnMut(Told) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, asked) = channel();
        let (unfinished, leaves) = (Arc::<AtomicUsize>::default(), Leaves::default());
        let desk = Desk {
            unfinished: unfinished.clone(),
            hand: Hand {
                host: host.clone(),
                home: home.clone(),
                writer,
            },
            host,
            home: home.clone(),
            tell: Box::new(tell),
            told: None,
            deed: None,
            leaves: leaves.clone(),
            refused_the_person_at: None,
            safety: Safety::default(),
        };
        let thread = std::thread::Builder::new()
            .name("fasticreator-save".to_owned())
            .spawn(move || desk.work_until_let_go(&asked))?;
        Ok(Self {
            home,
            jobs: Some(jobs),
            thread: Some(thread),
            unfinished,
            leaves,
        })
    }

    /// Отдаёт начатую запись. Двух сразу у проекта не бывает, поэтому очередь не растёт.
    pub fn write(&self, saving: Saving, reason: SaveReason) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::Write(Box::new(saving), reason));
    }

    /// Отдаёт просьбу, которая ждёт конца нынешней записи. Дальше окно ей не нужно.
    pub fn save_next(&self, next: NextSave) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::SaveNext(Box::new(next)));
    }

    /// Проверяет, не прошла ли беда с файлом. Не прошла — расскажет о ней.
    pub fn look_again(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::LookAgain);
    }

    /// Смотрит, лежит ли работа в своём файле на самом деле, и рассказывает ([`Told::FileChecked`]).
    pub fn check_file(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::CheckFile);
    }

    /// То же, а работы там нет — записывает её. Кадра для этого не нужно: окно могли и свернуть.
    pub fn check_then_save(&self, save: NextSave) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::CheckThenSave(Box::new(save)));
    }

    /// Кладёт нынешнюю работу копией в сторону и рассказывает, где она.
    pub fn put_aside(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::PutAside);
    }

    /// Нынешнюю запись ждут, чтобы расстаться с проектом. Замолчит диск — держать человека она не вправе.
    pub fn is_waited_for(&self) {
        if self.is_busy() {
            self.leaves.begins();
        }
    }

    /// Осталось ли что-нибудь, о чём ещё не рассказали. Ядро узнаёт о конце записи мгновением раньше.
    pub fn is_busy(&self) -> bool {
        self.unfinished.load(Ordering::Acquire) > 0
    }

    /// Сохранять ли проект самому и как часто. Срок действует сразу, а отсчёт при этом не начинается заново.
    pub fn save_itself(&self, wanted: Autosaving) {
        self.home.set_autosaving(wanted);
        self.send(Job::NewChoice);
    }

    /// Класть ли страховочные копии и как часто. Действует так же.
    pub fn keep_copies(&self, wanted: SafetyCopies) {
        self.home.set_safety_copies(wanted);
        self.send(Job::NewChoice);
    }

    /// Уходит. Диск не отвечает — его не ждут: зовут это, когда работа уже сбережена.
    pub fn leave(mut self) {
        if self.is_busy() {
            drop(self.thread.take());
        }
    }

    /// Вышел срок страховочной копии.
    #[cfg(test)]
    pub fn copy_is_due(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::CopyIsDue);
    }

    /// Потока не стало, а окно об этом не просило. Отвечать на взятое теперь некому.
    #[cfg(test)]
    pub fn vanishes(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::Vanish);
    }

    #[cfg(test)]
    pub fn time_is_up(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::TimeIsUp);
    }

    fn send(&self, job: Job) {
        // Очередь закрывает только `drop`, а поток кончается лишь вместе с ней.
        if let Some(jobs) = &self.jobs
            && jobs.send(job).is_err()
        {
            eprintln!("Писарь проекта упал: записать нечем");
        }
    }
}

impl Drop for Scribe {
    /// Начатое дописывают: файл не должен меняться после того, как окна уже нет. Но завис диск — ждут не дольше срока: работа, с которой ушли, к этому мигу сбережена или
    /// отпущена, а программа обязана закончиться.
    fn drop(&mut self) {
        // С этого мига записи, которой диск не отвечает, не ждёт никто.
        self.leaves.begins();
        self.jobs.take();
        let Some(thread) = self.thread.take() else {
            return;
        };
        let until = Instant::now() + self.home.writes_end_within();
        while !thread.is_finished() {
            if Instant::now() >= until {
                say(format_args!(
                    "The disk still holds the project file, and the program ends without it"
                ));
                return;
            }
            std::thread::sleep(LOOKS_EVERY);
        }
        if thread.join().is_err() {
            eprintln!("Писарь проекта упал раньше, чем его остановили");
        }
    }
}

/// Рука писаря: всё, для чего нужен диск под файлом проекта. Диск бывает и зависшим, и ждать его сам писарь не вправе: за ним ещё и копии.
#[derive(Clone)]
struct Hand {
    host: Host,
    home: ProjectHome,
    /// Пишут им и двое сразу: прежняя запись бывает и зависшей.
    writer: Arc<dyn ProjectWriter>,
}

/// То, что лежит у писаря на столе.
struct Desk {
    unfinished: Arc<AtomicUsize>,
    hand: Hand,
    host: Host,
    home: ProjectHome,
    tell: Box<dyn FnMut(Told) + Send>,
    /// О чём человеку уже сказали, и в котором проекте.
    told: Option<(ProjectTurn, FileTrouble)>,
    /// За что он взялся и ещё не рассказал, чем это кончилось.
    deed: Option<Deed>,
    leaves: Leaves,
    /// Когда сорвалась запись, о которой просил человек. `None` — последняя не сорвалась или просил не он.
    refused_the_person_at: Option<Instant>,
    safety: Safety,
}

/// Что писарь помнит о страховочных копиях.
#[derive(Default)]
struct Safety {
    period: Period,
    /// Докуда дошла работа, которая лежит в последней из них.
    kept: Option<Reached>,
}

/// Чего ждёт писарь.
struct Left {
    until_autosave: Option<Duration>,
    until_copy: Option<Duration>,
}

impl Left {
    fn nearest(&self) -> Option<Duration> {
        let both = [self.until_autosave, self.until_copy];
        both.into_iter().flatten().min()
    }
}

impl Desk {
    /// Делает, о чём просят, пока просить ещё есть кому.
    fn serve(&mut self, asked: &Receiver<Job>) {
        let mut period = Period::beginning(Instant::now());
        self.safety.period = Period::beginning(Instant::now());
        loop {
            let left = self.left(&mut period, Instant::now());
            let job = match left.nearest() {
                Some(left) => asked.recv_timeout(left),
                None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match job {
                Ok(Job::Write(saving, reason)) => {
                    self.write(*saving, reason);
                    self.has_told();
                }
                Ok(Job::SaveNext(next)) => {
                    self.deed = Some(Deed::SaveNext);
                    self.save_next(*next);
                    self.has_told();
                }
                Ok(Job::NewChoice) => {}
                Ok(Job::LookAgain) => {
                    self.deed = Some(Deed::Look);
                    if let Some((spot, trouble)) = self.look_again() {
                        (self.tell)(Told::Stuck(spot, trouble, SaveReason::User));
                    }
                    self.has_told();
                }
                Ok(Job::CheckFile) => {
                    self.deed = Some(Deed::CheckFile);
                    let there = self.check_file();
                    (self.tell)(Told::FileChecked(there));
                    self.has_told();
                }
                Ok(Job::CheckThenSave(save)) => {
                    self.deed = Some(Deed::CheckThenSave);
                    let there = self.check_file();
                    (self.tell)(Told::FileChecked(there));
                    if there == StillThere::No {
                        self.deed = Some(Deed::SaveNext);
                        self.save_next(*save);
                    }
                    self.has_told();
                }
                Ok(Job::PutAside) => {
                    self.deed = Some(Deed::PutAside);
                    let work = Work::of(&self.host, &self.home);
                    let aside = self.home.put_aside(work);
                    (self.tell)(Told::PutAside(aside));
                    self.has_told();
                }
                #[cfg(test)]
                Ok(Job::TimeIsUp) => {
                    self.deed = Some(Deed::Look);
                    self.save_itself();
                    self.has_told();
                }
                #[cfg(test)]
                Ok(Job::CopyIsDue) => {
                    self.deed = Some(Deed::Look);
                    self.keep_safe_or_own_up();
                    self.has_told();
                }
                #[cfg(test)]
                Ok(Job::Vanish) => return,
                Err(RecvTimeoutError::Timeout) => {
                    let left = self.left(&mut period, Instant::now());
                    // Сперва файл: что легло в него, в копии уже не нуждается.
                    if left.until_autosave.is_some_and(|left| left.is_zero()) {
                        self.unfinished.fetch_add(1, Ordering::AcqRel);
                        self.deed = Some(Deed::Look);
                        self.save_itself();
                        self.has_told();
                        period = Period::beginning(Instant::now());
                    }
                    self.keep_safe_in_time();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Сколько ждать каждого срока. Автосохранению, которое вот-вот наступит, копия уступает.
    fn left(&mut self, period: &mut Period, now: Instant) -> Left {
        let until_autosave = period.left(self.home.autosaving(), now);
        let until_copy = self.until_copy(now).map(|copy| match until_autosave {
            Some(save) if save > copy && save - copy <= AUTOSAVE_GOES_FIRST => save,
            _ => copy,
        });
        Left {
            until_autosave,
            until_copy,
        }
    }

    fn until_copy(&mut self, now: Instant) -> Option<Duration> {
        let SafetyCopies { is_on, every } = self.home.safety_copies();
        self.safety.period.left(Autosaving { is_on, every }, now)
    }

    /// Кладёт копию, если вышел её срок.
    fn keep_safe_in_time(&mut self) {
        let now = Instant::now();
        if self.until_copy(now).is_some_and(|left| left.is_zero()) {
            // Отсчёт начинают раньше, чем смотрят на работу: правка, которая выйдет, пока копию пишут, ждать лишнего не должна.
            self.safety.period = Period::beginning(now);
            self.keep_safe_or_own_up();
        }
    }

    /// Кладёт копию работы, которой нет в её файле. Движение, которое ещё под рукой, в неё не входит, и ждать его незачем. Не поменялось ничего — не
    /// пишут тоже ничего.
    fn keep_safe(&mut self) {
        let reached = self.home.reached(&self.host);
        if !self.home.has_work(&self.host) {
            // Работа вернулась к той, что лежит в файле: копия того, от чего отказались, ни к чему.
            if self.safety.kept.take().is_some() {
                let home = self.home.clone();
                within(&|| self.home.places_answer_within(), move || {
                    home.is_safe_in_file(reached);
                });
            }
            return;
        }
        if self.safety.kept == Some(reached) {
            return;
        }
        let work = Arc::new(Work::of(&self.host, &self.home));
        let kept = self
            .home
            .keep_safe(&work, &|| self.home.places_answer_within());
        let was_homeless = self.home.becomes_homeless(work.turn, kept.is_err());
        match kept {
            Ok(_) => {
                self.safety.kept = Some(work.reached());
                if was_homeless {
                    (self.tell)(Told::SafeAgain);
                }
            }
            Err(why) if !was_homeless => (self.tell)(Told::NotSafe(why)),
            Err(_) => {}
        }
    }

    /// Отдаёт дело руке и ждёт её, пока `patience` не скажет, что ждать больше незачем: тогда ответа нет, а рука остаётся со своим диском одна, и следующее дело возьмёт другая. Страховочные копии
    /// тем временем ложатся: места у них другие.
    fn by_hand<Done: Send + 'static>(
        &mut self,
        act: impl FnOnce(&Hand) -> Done + Send + 'static,
        mut is_enough: impl FnMut(&mut Self) -> bool,
    ) -> Option<Done> {
        let (tell, told) = channel();
        let (hand, act) = (self.hand.clone(), Arc::new(Mutex::new(Some(act))));
        let working = std::thread::Builder::new()
            .name("fasticreator-hand".to_owned())
            .spawn({
                let (hand, act) = (hand.clone(), act.clone());
                move || {
                    if let Some(act) = whole(&act).take() {
                        // Ответа могли уже и не дождаться.
                        let _ = tell.send(act(&hand));
                    }
                }
            });
        let working = match working {
            Ok(working) => working,
            Err(error) => {
                // Второго потока система не дала: копии подождут, а файл — нет.
                say(format_args!("The project is saved without help: {error}"));
                let act = whole(&act).take();
                return match act {
                    Some(act) => Some(act(&hand)),
                    None => unreachable!("поток не начался, и дела никто не брал"),
                };
            }
        };
        let began = Instant::now();
        loop {
            match told.recv_timeout(LOOKS_UP_EVERY) {
                Ok(done) => return Some(done),
                Err(RecvTimeoutError::Timeout) => {
                    // Исправный диск отвечает раньше, и копия записанного уже не нужна.
                    if began.elapsed() >= AUTOSAVE_GOES_FIRST {
                        self.keep_safe_in_time();
                    }
                    if is_enough(self) {
                        return None;
                    }
                }
                // Рука упала. Чем это кончилось для дела, которое ей дали, скажет тот же, кто отвечает за упавшего писаря.
                Err(RecvTimeoutError::Disconnected) => match working.join() {
                    Err(why) => std::panic::resume_unwind(why),
                    Ok(()) => unreachable!("рука ушла, ничего не сказав"),
                },
            }
        }
    }

    /// Смотрит, не прошла ли беда с файлом. Диск не ответил вовремя — известно то же, что и раньше.
    fn look_again(&mut self) -> Option<(Spot, FileTrouble)> {
        let until = Instant::now() + self.home.writes_end_within();
        let seen = self.by_hand(
            |hand| hand.home.look_again(&hand.host),
            |_| Instant::now() >= until,
        );
        seen.unwrap_or_else(|| self.home.known_trouble())
    }

    /// Лежит ли работа в файле. Диск не ответил вовремя — не лежит: не узнать — это не «да».
    fn check_file(&mut self) -> StillThere {
        let (about, until) = (
            self.home.turn(),
            Instant::now() + self.home.writes_end_within(),
        );
        let seen = self.by_hand(
            move |hand| hand.home.looks_into_its_file(&hand.host, about),
            |_| Instant::now() >= until,
        );
        seen.unwrap_or_else(|| self.home.has_left_its_file(&self.host, about))
    }

    /// Пишет файл и говорит, лёг ли он.
    fn write(&mut self, saving: Saving, reason: SaveReason) -> bool {
        let saving = Arc::new(saving);
        self.deed = Some(Deed::Write(saving.clone(), reason));
        let mut watch = Watch::over(&saving, reason);
        let stored = self.by_hand(
            {
                let saving = saving.clone();
                move |hand| saving.carry_out(&hand.host, &*hand.writer)
            },
            |desk| desk.is_given_up(&mut watch),
        );
        self.leaves.is_over();
        self.tell_the_end(&saving, reason, stored.unwrap_or(Err(StoreError::Silent)))
    }

    /// Говорит, чем кончилась запись. Легла ли она.
    fn tell_the_end(
        &mut self,
        saving: &Saving,
        reason: SaveReason,
        stored: Result<(), StoreError>,
    ) -> bool {
        let (spot, is_at_home) = (saving.spot(), saving.is_at_home());
        let is_counter = saving.is_counter();
        if let Err(StoreError::NotStored(why)) = &stored
            && !is_counter
        {
            self.told = why.trouble().map(|trouble| (self.home.turn(), trouble));
        }
        let is_stored = stored.is_ok();
        let is_refused = !is_stored && !is_counter && reason == SaveReason::User;
        self.refused_the_person_at = is_refused.then(Instant::now);
        (self.tell)(Told::Ended(Ended {
            spot,
            is_at_home,
            reason,
            is_counter,
            stored,
        }));
        is_stored
    }

    fn save_itself(&mut self) {
        let has_work = self.home.has_work(&self.host);
        if let Some(trouble) = self.home.trouble() {
            // В проекте ничего нового: ради одного взгляда или счёта номеров чужой файл не перечитывают. А спросить у замка не стоит
            // ничего, и окно узнает, что файл освободился.
            if !has_work && matches!(trouble, FileTrouble::ChangedOutside { .. }) {
                return;
            }
            if let Some((spot, trouble)) = self.look_again() {
                let turn = self.home.turn();
                let is_known = |(known, told): (ProjectTurn, FileTrouble)| {
                    known == turn && told.is_like(trouble)
                };
                if has_work && !self.told.is_some_and(is_known) {
                    self.told = Some((turn, trouble));
                    (self.tell)(Told::Stuck(spot, trouble, SaveReason::Autosave));
                }
                return;
            }
        }
        self.told = None;
        let began = Instant::now();
        let scope = AutosaveScope::Everything;
        if let Some(saving) = self.home.begin_autosave(&self.host, scope)
            && self.write(saving, SaveReason::Autosave)
        {
            // Всё до этого мига лежит в файле, и срок копии считают отсюда: правка, которая вышла, пока файл писали, подождёт следующего.
            self.safety.period = Period::beginning(began);
        }
    }
}

/// Сколько осталось до следующей записи.
#[derive(Clone, Copy)]
struct Period {
    since: Instant,
    was_on: bool,
}

impl Default for Period {
    fn default() -> Self {
        Self::beginning(Instant::now())
    }
}

impl Period {
    const fn beginning(now: Instant) -> Self {
        Self {
            since: now,
            was_on: true,
        }
    }

    /// `None` — само собой ничего не случится.
    fn left(&mut self, wanted: Autosaving, now: Instant) -> Option<Duration> {
        if wanted.is_on && !self.was_on {
            // Только что включили: писать в тот же миг человек не просил.
            self.since = now;
        }
        self.was_on = wanted.is_on;
        let passed = now.saturating_duration_since(self.since);
        wanted.is_on.then(|| wanted.every.saturating_sub(passed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Срок выбирает человек: выбор действует сразу, а отсчёт заново не начинает. Включили — ждут полный срок.
    #[test]
    fn a_new_period_does_not_start_the_count_again() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let every = |seconds| Autosaving {
            is_on: true,
            every: Duration::from_secs(seconds),
        };
        let off = Autosaving {
            is_on: false,
            ..every(30)
        };
        let mut period = Period::beginning(start);
        let left = |period: &mut Period, wanted, now| {
            let left: Option<Duration> = period.left(wanted, at(now));
            left.map(|left| left.as_secs())
        };
        assert_eq!(left(&mut period, every(30), 10), Some(20));
        assert_eq!(left(&mut period, every(120), 10), Some(110));
        assert_eq!(left(&mut period, every(60), 70), Some(0));
        assert_eq!(left(&mut period, off, 80), None);
        assert_eq!(left(&mut period, every(30), 200), Some(30));
        assert_eq!(left(&mut period, every(30), 210), Some(20));
    }
}
