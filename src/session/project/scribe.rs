//! Писарь: поток, который пишет файл открытого проекта, когда попросили и когда вышел срок автосохранения.
//!
//! Срок считает он сам, а не кадр окна. Свёрнутому и закрытому другим окну рабочий стол кадров не заказывает, и всё, что ждёт
//! кадра, в нём стоит; а работа человека обязана дойти до файла и тогда. У окна и у службы писарь один и тот же.
use super::{
    copies::{KeptCopy, NotKept, Work},
    home::ProjectHome,
    places::{Lifetime, PLACE_ANSWERS_WITHIN},
    saving::{Saving, StoreError},
};
use crate::{
    editor::AutosaveScope,
    project_file::{FileTrouble, ProjectWriter},
    saving::{Autosaving, SaveReason},
};
use kernel::{Host, Parting, ProjectTurn};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Что рассказывает писарь. Ядро обо всём этом уже знает.
#[derive(Debug)]
pub enum Told {
    Ended(Ended),
    /// В файл нельзя. Вышел срок — об одной беде говорят один раз и пробуют дальше: она может пройти сама. Спросил человек —
    /// отвечают каждый раз.
    Stuck(FileTrouble, SaveReason),
    /// Работу положили в сторону. `parting` — согласие расстаться ровно с тем, что в копии.
    PutAside {
        parting: Parting,
        copy: Result<KeptCopy, NotKept>,
    },
}

/// Чем кончилась запись. Проект за это время могли и сменить: тогда ответ не о нынешнем.
#[derive(Debug)]
pub struct Ended {
    /// Имя, под которым файл знает человек.
    pub path: PathBuf,
    pub reason: SaveReason,
    /// Дописывали один счёт номеров.
    pub is_counter: bool,
    pub stored: Result<(), StoreError>,
}

enum Job {
    Write(Box<Saving>, SaveReason),
    /// Человек спрашивает, что с файлом.
    LookAgain,
    /// Человек расстаётся со своей работой, но просит её не терять.
    PutAside,
    /// Человек включил автосохранение, выключил или поменял срок.
    NewChoice,
    /// Проверкам ждать настоящего срока некогда.
    #[cfg(test)]
    TimeIsUp,
}

pub struct Scribe {
    home: ProjectHome,
    /// `None` — писарь уже заканчивает.
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    /// Сколько дел взято и ещё не рассказано, чем они кончились.
    unfinished: Arc<AtomicUsize>,
}

impl Scribe {
    /// `tell` зовут из потока писаря, и дела он в это время не делает.
    pub fn start(
        host: Host,
        home: ProjectHome,
        writer: Box<dyn ProjectWriter>,
        tell: impl FnMut(Told) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, asked) = channel();
        let unfinished = Arc::<AtomicUsize>::default();
        let desk = Desk {
            unfinished: unfinished.clone(),
            host,
            home: home.clone(),
            writer,
            tell: Box::new(tell),
            told: None,
        };
        let thread = std::thread::Builder::new()
            .name("fasticreator-save".to_owned())
            .spawn(move || desk.work(&asked))?;
        Ok(Self {
            home,
            jobs: Some(jobs),
            thread: Some(thread),
            unfinished,
        })
    }

    /// Отдаёт начатую запись. Двух сразу у проекта не бывает, поэтому очередь не растёт.
    pub fn write(&self, saving: Saving, reason: SaveReason) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::Write(Box::new(saving), reason));
    }

    /// Проверяет, не прошла ли беда с файлом. Не прошла — расскажет о ней.
    pub fn look_again(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::LookAgain);
    }

    /// Кладёт нынешнюю работу копией в сторону и рассказывает, где она.
    pub fn put_aside(&self) {
        self.unfinished.fetch_add(1, Ordering::AcqRel);
        self.send(Job::PutAside);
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

    /// Уходит. Диск не отвечает — его не ждут: зовут это, когда работа уже сбережена.
    pub fn leave(mut self) {
        if self.is_busy() {
            drop(self.thread.take());
        }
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
    /// Начатое дописывают: файл не должен меняться после того, как окна уже нет.
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Писарь проекта упал раньше, чем его остановили");
        }
    }
}

/// То, что лежит у писаря на столе.
struct Desk {
    unfinished: Arc<AtomicUsize>,
    host: Host,
    home: ProjectHome,
    writer: Box<dyn ProjectWriter>,
    tell: Box<dyn FnMut(Told) + Send>,
    /// О чём человеку уже сказали, и в котором проекте.
    told: Option<(ProjectTurn, FileTrouble)>,
}

impl Desk {
    fn work(mut self, asked: &Receiver<Job>) {
        let mut period = Period::beginning(Instant::now());
        loop {
            let left = period.left(self.home.autosaving(), Instant::now());
            let job = match left {
                Some(left) => asked.recv_timeout(left),
                None => asked.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match job {
                Ok(Job::Write(saving, reason)) => {
                    self.write(&saving, reason);
                    // Запись кончилась, и её файл больше никого не держит.
                    drop(saving);
                    self.unfinished.fetch_sub(1, Ordering::AcqRel);
                }
                Ok(Job::NewChoice) => {}
                Ok(Job::LookAgain) => {
                    if let Some(trouble) = self.home.look_again(&self.host) {
                        (self.tell)(Told::Stuck(trouble, SaveReason::User));
                    }
                    self.unfinished.fetch_sub(1, Ordering::AcqRel);
                }
                Ok(Job::PutAside) => {
                    let work = Arc::new(Work::of(&self.host, &self.home));
                    let parting = Parting::losing(work.turn, work.at.work);
                    // С этой версией расстаются насовсем: копия до перезагрузки её не заменит. А зависшее место не держит ни
                    // человека, который ждёт чужую версию, ни окно, которое закрывают.
                    let places = self.home.safe_places();
                    let copy = places.keep(&work, Lifetime::Lasting, &|| PLACE_ANSWERS_WITHIN);
                    if copy.is_ok() {
                        work.is_safe();
                    }
                    (self.tell)(Told::PutAside { parting, copy });
                    self.unfinished.fetch_sub(1, Ordering::AcqRel);
                }
                #[cfg(test)]
                Ok(Job::TimeIsUp) => {
                    self.save_itself();
                    self.unfinished.fetch_sub(1, Ordering::AcqRel);
                }
                Err(RecvTimeoutError::Timeout) => {
                    self.unfinished.fetch_add(1, Ordering::AcqRel);
                    self.save_itself();
                    self.unfinished.fetch_sub(1, Ordering::AcqRel);
                    period = Period::beginning(Instant::now());
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn write(&mut self, saving: &Saving, reason: SaveReason) {
        let stored = saving.carry_out(&self.host, &*self.writer);
        if let Err(StoreError::NotStored(why)) = &stored
            && !saving.is_counter()
        {
            self.told = why.trouble().map(|trouble| (self.home.turn(), trouble));
        }
        (self.tell)(Told::Ended(Ended {
            path: saving.path().to_owned(),
            reason,
            is_counter: saving.is_counter(),
            stored,
        }));
    }

    fn save_itself(&mut self) {
        let has_work = self.home.has_work(&self.host);
        if let Some(trouble) = self.home.trouble() {
            // В проекте ничего нового: ради одного взгляда или счёта номеров чужой файл не перечитывают. А спросить у замка не стоит
            // ничего, и окно узнает, что файл освободился.
            if !has_work && matches!(trouble, FileTrouble::ChangedOutside { .. }) {
                return;
            }
            if let Some(trouble) = self.home.look_again(&self.host) {
                let turn = self.home.turn();
                let is_known = |(known, told): (ProjectTurn, FileTrouble)| {
                    known == turn && told.is_like(trouble)
                };
                if has_work && !self.told.is_some_and(is_known) {
                    self.told = Some((turn, trouble));
                    (self.tell)(Told::Stuck(trouble, SaveReason::Autosave));
                }
                return;
            }
        }
        self.told = None;
        let scope = AutosaveScope::Everything;
        if let Some(saving) = self.home.begin_autosave(&self.host, scope) {
            self.write(&saving, SaveReason::Autosave);
        }
    }
}

/// Сколько осталось до следующей записи.
struct Period {
    since: Instant,
    was_on: bool,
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
