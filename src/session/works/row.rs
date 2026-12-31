//! Ряд исполнителей: потоки, которые берут работы у ядра, делают их и сдают.
//!
//! Потоки поделены по родам занятости, ряд один на программу. Будят их ядро и сами расчёты, а не кадр окна, поэтому свёрнутое окно
//! работу не останавливает. Служба, которая упала, кончает свою работу отказом, а поток берётся за следующую. Поток, который завис вместе
//! с диском, больше не ждут: на его место встаёт новый ([`super::crew`]). Готовое, которое не взяли сразу, сдаёт отдельный поток: чужой час счёта его не
//! задержит.
use super::{
    craft::Occupation,
    crew::{Crew, Hand, Patience, Post},
    drafts::Placed,
    service::{Held, Service, crashed},
    tools::Tools,
    underway::Desk,
};
use kernel::{Ear, Host, Outcome, Waker, WeakHost, reasons};
use protocol::{InputVersions, Refusal, RefusalCode};
use std::{
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

/// Сколько ждать звонка, когда работ нет: разбудят раньше.
const ASLEEP: Duration = Duration::from_secs(3_600);
/// Сколько ждать потоков в конце. Не настройка: остановиться им уже велено, и обычно это мгновения, а зависший диск не должен держать
/// программу, работа которой записана.
const LEAVE_WITHIN: Duration = Duration::from_secs(2);
/// Сколько после этого ждать, пока уберут готовое, которое не приняли. Своё время, а не остаток того: зависший поток съел бы его целиком, и файлы остались бы
/// лежать у человека.
const CLEAN_WITHIN: Duration = Duration::from_secs(1);
/// Как часто смотреть, ушли ли они.
const LOOKS_EVERY: Duration = Duration::from_millis(2);

/// Сколько работ одного рода делать разом.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtOnce {
    pub files: NonZeroUsize,
    pub downloads: NonZeroUsize,
    pub sounds: NonZeroUsize,
    pub networks: NonZeroUsize,
    pub helpers: NonZeroUsize,
}

impl AtOnce {
    pub(super) const fn of(&self, occupation: Occupation) -> usize {
        let most = match occupation {
            Occupation::Files => self.files,
            Occupation::Downloads => self.downloads,
            Occupation::Sound => self.sounds,
            Occupation::Networks => self.networks,
            Occupation::Helpers => self.helpers,
            Occupation::Ahead(_) => NonZeroUsize::MIN,
        };
        most.get()
    }
}

/// Сколько работе каждого рода можно не подавать признаков жизни.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silence {
    pub files: Duration,
    pub downloads: Duration,
    pub sounds: Duration,
    pub networks: Duration,
    pub helpers: Duration,
    pub ahead: Duration,
}

impl Silence {
    pub(super) const fn of(&self, occupation: Occupation) -> Duration {
        match occupation {
            Occupation::Files => self.files,
            Occupation::Downloads => self.downloads,
            Occupation::Sound => self.sounds,
            Occupation::Networks => self.networks,
            Occupation::Helpers => self.helpers,
            Occupation::Ahead(_) => self.ahead,
        }
    }
}

/// Из кого состоит ряд.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Staff {
    pub at_once: AtOnce,
    pub silence: Silence,
    pub patience: Patience,
}

/// Общее у всех потоков ряда.
struct Shared {
    host: WeakHost,
    services: Vec<Arc<dyn Service>>,
    tools: Tools,
    crew: Arc<Crew>,
    threads: Mutex<Vec<(Hand, JoinHandle<()>)>>,
    /// Готовое, которое не взяли сразу: рука заказчика занята, или человек расстаётся с проектом.
    held: Mutex<Vec<Held>>,
    /// Звонки потоков: в конце программы будят всех.
    wakers: Mutex<Vec<(Hand, Waker)>>,
    /// Будит смотрителя и того, кто сдаёт отложенное.
    for_overseers: Waker,
    is_over: AtomicBool,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn is_over(&self) -> bool {
        self.is_over.load(Ordering::Acquire)
    }

    /// Ставит потоки на все пустые места, на какие ещё можно.
    fn fill_places(self: &Arc<Self>) -> std::io::Result<()> {
        while let Some(post) = self.crew.short_of() {
            let hand = self.crew.join(post);
            let shared = Arc::clone(self);
            let thread = Builder::new().name(post.name().to_owned());
            let thread = thread.spawn(move || {
                match post {
                    Post::Does(occupation) => shared.work(hand, occupation),
                    Post::HandsIn => shared.hand_in(hand),
                }
                shared.crew.leave(hand);
                lock(&shared.wakers).retain(|(own, _)| *own != hand);
                // Место освободилось, и смотритель мог ждать именно его.
                shared.for_overseers.wake();
            });
            self.crew.set_denied(thread.is_err());
            // Не встал — место снова пустое.
            let thread = thread.inspect_err(|_| self.crew.leave(hand))?;
            let mut threads = lock(&self.threads);
            // Ушедшие зависшие: каждого уже заменили.
            threads.retain(|(_, thread)| !thread.is_finished());
            threads.push((hand, thread));
        }
        Ok(())
    }

    fn kinds_of(&self, occupation: Occupation) -> Vec<String> {
        let own = self.services.iter();
        let own = own.filter(|service| service.occupation() == occupation);
        own.map(|service| service.capability().id).collect()
    }

    /// Ухо потока. Конец программы его разбудит, когда бы ни пришёл.
    fn heard_to_the_end(&self, hand: Hand, ear: Ear) -> Ear {
        lock(&self.wakers).push((hand, ear.waker()));
        ear
    }

    fn work(&self, hand: Hand, occupation: Occupation) {
        let own = self.services.iter();
        let own = own.filter(|service| service.occupation() == occupation);
        let own: Vec<_> = own
            .map(|service| (service.capability().id, service))
            .collect();
        let kinds: Vec<&str> = own.iter().map(|(kind, _)| kind.as_str()).collect();
        let Some(ear) = self
            .host
            .upgrade()
            .map(|host| host.ear_for_executors(&kinds))
        else {
            return;
        };
        let mut ear = self.heard_to_the_end(hand, ear);
        while !self.is_over() {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            let Some(run) = host.start_next_job(&kinds) else {
                drop(host);
                ear.wait_for_news(ASLEEP);
                continue;
            };
            let service = own.iter().find(|(kind, _)| kind == run.kind());
            let Some((_, service)) = service else {
                let _ = host.finish_job(run, Outcome::Failed(crashed()), &InputVersions::new());
                continue;
            };
            let helpers = self.crew.begin(hand, &run);
            let desk = Desk {
                tools: &self.tools,
                helpers: &helpers,
                patience: self.crew.patience(),
            };
            // Упасть служба может и не в расчёте: сверяя вход или готовя правку. Брошенную работу ядро закончит само, а поток нужен и
            // следующим.
            let working = AssertUnwindSafe(|| Arc::clone(service).work(&host, run, &desk));
            let held = catch_unwind(working).unwrap_or_default();
            if let Some(held) = held {
                lock(&self.held).push(held);
                // Нести его снова могли позвать как раз между отказом и этой строкой: тот звонок уже прозвенел, и другого может не быть.
                self.for_overseers.wake();
            }
            if !self.crew.end(hand) {
                return;
            }
        }
    }

    /// Сдаёт то, что не взяли сразу, каждое по одному разу за звонок.
    fn hand_in(&self, hand: Hand) {
        let Some(ear) = self.host.upgrade().map(|host| host.ear_for_overseers()) else {
            return;
        };
        let mut ear = self.heard_to_the_end(hand, ear);
        while !self.is_over() {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            let waiting = lock(&self.held).len();
            for _ in 0..waiting {
                let held = {
                    let mut held = lock(&self.held);
                    if held.is_empty() {
                        break;
                    }
                    held.remove(0)
                };
                // Сдавая, тоже можно зависнуть: перед этим ещё раз смотрят на диск.
                let _ = self.crew.begin(hand, held.run());
                let handing = AssertUnwindSafe(|| held.bring_again(&host));
                let still = catch_unwind(handing).unwrap_or_default();
                lock(&self.held).extend(still);
                if !self.crew.end(hand) {
                    return;
                }
            }
            drop(host);
            ear.wait_for_news(ASLEEP);
        }
    }

    /// Смотрит, все ли остановились, кому велели. Спит, пока никого не останавливают.
    fn watch(self: &Arc<Self>, mut ear: Ear) {
        let mut asleep = ASLEEP;
        let mut stuck: Vec<Post> = Vec::new();
        loop {
            ear.wait_for_news(asleep);
            if self.is_over() {
                return;
            }
            let looked = self.crew.look(Instant::now());
            let Some(host) = self.host.upgrade() else {
                return;
            };
            for stuck in looked.stuck {
                if self.crew.give_up_on(&host, stuck) {
                    let job = stuck.job.0;
                    eprintln!("Работа {job} не останавливается, и её больше не ждут");
                }
            }
            if let Err(error) = self.fill_places() {
                eprintln!("Новый поток на место зависшего не встал: {error}");
            }
            self.tell_who_serves(&host, &mut stuck);
            asleep = looked.again_in.unwrap_or(ASLEEP);
        }
    }

    /// Говорит ядру, за какие работы браться некому: очередь к ним кончается отказом, а не стоит вечно. Появились руки — берут снова. `stuck` — где
    /// их не было в прошлый раз.
    fn tell_who_serves(&self, host: &Host, stuck: &mut Vec<Post>) {
        for post in self.crew.posts() {
            let serves = self.crew.serves(*post);
            let was_stuck = stuck.contains(post);
            match post {
                // Отложенное копится и после: сдавать его по-прежнему некому.
                Post::HandsIn if !serves => self.turn_away_held(host),
                Post::Does(occupation) if serves == was_stuck => {
                    let kinds = self.kinds_of(*occupation);
                    let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
                    if serves {
                        host.take_jobs_again(&kinds);
                    } else {
                        host.turn_away_jobs(&kinds, &without_hands());
                    }
                }
                _ => {}
            }
            if serves {
                stuck.retain(|own| own != post);
            } else if !was_stuck {
                stuck.push(*post);
            }
        }
    }

    fn turn_away_held(&self, host: &Host) {
        let held = std::mem::take(&mut *lock(&self.held));
        let files = held.into_iter();
        let files = files.flat_map(|held| held.turn_away(host, without_hands()));
        leave_files(files.collect());
    }
}

/// Убирает файлы, которых не дождались. В своём потоке: диск мог и зависнуть, а ждать его некому.
fn leave_files(files: Vec<Placed>) -> Option<JoinHandle<()>> {
    if files.is_empty() {
        return None;
    }
    let thread = Builder::new().name("works-cleanup".to_owned());
    let thread = thread.spawn(move || drop(files));
    thread
        .inspect_err(|error| eprintln!("Лишние файлы убрать некому: {error}"))
        .ok()
}

/// Все, кто делает такое, зависли, а новых больше не заводят.
pub(super) fn without_hands() -> Refusal {
    Refusal::new(RefusalCode::Busy).because(reasons::EXECUTORS_STUCK)
}

/// Потоки ряда. Живут, пока жив он.
pub(super) struct Row {
    shared: Arc<Shared>,
    watch: Option<JoinHandle<()>>,
}

impl Row {
    /// Заводит потоки для тех родов, которые кому-то нужны.
    pub fn start(
        host: &Host,
        services: Vec<Arc<dyn Service>>,
        tools: Tools,
        staff: &Staff,
    ) -> std::io::Result<Self> {
        let ear = host.ear_for_overseers();
        let mut occupations: Vec<Occupation> = Vec::new();
        for occupation in services.iter().map(|service| service.occupation()) {
            if !occupations.contains(&occupation) {
                occupations.push(occupation);
            }
        }
        let crew = Crew::new(staff, occupations);
        let shared = Arc::new(Shared {
            host: host.weak(),
            services,
            tools,
            crew: Arc::new(crew),
            threads: Mutex::default(),
            held: Mutex::default(),
            wakers: Mutex::default(),
            for_overseers: ear.waker(),
            is_over: AtomicBool::new(false),
        });
        let mut row = Self {
            shared: Arc::clone(&shared),
            watch: None,
        };
        shared.fill_places()?;
        let watch = Builder::new().name("works-watch".to_owned());
        row.watch = Some(watch.spawn(move || shared.watch(ear))?);
        Ok(row)
    }

    pub fn crew(&self) -> &Arc<Crew> {
        &self.shared.crew
    }

    /// Скольких потоков будут будить в конце.
    #[cfg(test)]
    pub fn heard(&self) -> usize {
        lock(&self.shared.wakers).len()
    }
}

impl Drop for Row {
    /// Начатому велят остановиться, ждущее в очереди кончается, а готового больше не берут: документ к этому мигу уже записан.
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Release);
        let host = self.shared.host.upgrade();
        if let Some(host) = &host {
            let services = self.shared.services.iter();
            let kinds: Vec<_> = services.map(|own| own.capability().id).collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            host.close_jobs(&kinds);
        }
        self.shared.crew.close();
        self.shared.for_overseers.wake();
        // Смотритель сам ничего не ждёт. После него новых потоков не прибавится.
        if self.watch.take().is_some_and(|watch| watch.join().is_err()) {
            eprintln!("Смотритель ряда упал");
        }
        let wakers = lock(&self.shared.wakers);
        wakers.iter().for_each(|(_, waker)| waker.wake());
        drop(wakers);
        let threads = std::mem::take(&mut *lock(&self.shared.threads));
        let until = Instant::now() + LEAVE_WITHIN;
        let is_awaited = |(hand, thread): &(Hand, JoinHandle<()>)| {
            !thread.is_finished() && !self.shared.crew.is_left(*hand)
        };
        while threads.iter().any(is_awaited) && Instant::now() < until {
            std::thread::sleep(LOOKS_EVERY);
        }
        for (_, thread) in threads {
            if !thread.is_finished() {
                eprintln!("Работа не остановилась вовремя, и программа её не ждёт");
            } else if thread.join().is_err() {
                eprintln!("Поток работ упал");
            }
        }
        let held = std::mem::take(&mut *lock(&self.shared.held));
        let ending = Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING);
        let files = held.into_iter().flat_map(|held| match &host {
            Some(host) => held.turn_away(host, ending.clone()),
            None => held.leave(),
        });
        let Some(cleanup) = leave_files(files.collect()) else {
            return;
        };
        let until = Instant::now() + CLEAN_WITHIN;
        while !cleanup.is_finished() && Instant::now() < until {
            std::thread::sleep(LOOKS_EVERY);
        }
    }
}
