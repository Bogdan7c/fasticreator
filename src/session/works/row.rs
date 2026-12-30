//! Ряд исполнителей: потоки, которые берут работы у ядра, делают их и сдают.
//!
//! Потоки поделены по родам занятости, ряд один на программу. Будят их ядро и сами расчёты, а не кадр окна, поэтому свёрнутое окно
//! работу не останавливает. Служба, которая упала, кончает свою работу отказом, а поток берётся за следующую. Поток, который завис вместе
//! с диском, больше не ждут: на его место встаёт новый ([`super::crew`]).
use super::{
    craft::Occupation,
    crew::{Crew, Hand, Patience},
    service::{Held, Service, crashed},
    tools::Tools,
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
        };
        most.get()
    }
}

/// Из кого состоит ряд.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Staff {
    pub at_once: AtOnce,
    pub patience: Patience,
}

/// Общее у всех потоков ряда.
struct Shared {
    host: WeakHost,
    services: Vec<Arc<dyn Service>>,
    tools: Tools,
    crew: Arc<Crew>,
    threads: Mutex<Vec<(Hand, JoinHandle<()>)>>,
    /// Итоги, которые ждут руки заказчика. Поток из-за них не стоит. Сдаёт их тот же род занятости: ему перед этим ещё раз смотреть на диск.
    held: Mutex<Vec<(Occupation, Held)>>,
    waker: Waker,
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
        while let Some(occupation) = self.crew.short_of() {
            let hand = self.crew.join(occupation);
            let shared = Arc::clone(self);
            let thread = Builder::new().name(occupation.name().to_owned());
            let thread = thread.spawn(move || {
                shared.work(hand, occupation);
                shared.crew.leave(hand);
                // Место освободилось, и смотритель мог ждать именно его.
                shared.waker.wake();
            });
            // Не встал — место снова пустое.
            let thread = thread.inspect_err(|_| self.crew.leave(hand))?;
            lock(&self.threads).push((hand, thread));
        }
        Ok(())
    }

    fn take_held(&self, occupation: Occupation) -> Option<Held> {
        let mut held = lock(&self.held);
        let at = held.iter().position(|(own, _)| *own == occupation)?;
        Some(held.remove(at).1)
    }

    /// Пробует сдать то, что в прошлый раз не взяли, каждое по одному разу. `false` — поток перестали ждать, и ему пора уходить.
    fn hand_in_held(&self, (hand, occupation): (Hand, Occupation), host: &Host) -> bool {
        let is_ours = |(own, _): &&(Occupation, Held)| *own == occupation;
        let waiting = lock(&self.held).iter().filter(is_ours).count();
        for _ in 0..waiting {
            let Some(held) = self.take_held(occupation) else {
                break;
            };
            // Сдавая, тоже можно зависнуть: смотритель обязан об этом знать.
            self.crew.begin(hand, held.run());
            let handing = AssertUnwindSafe(|| held.hand_in(host));
            let still = catch_unwind(handing).unwrap_or_default();
            lock(&self.held).extend(still.map(|still| (occupation, still)));
            if !self.crew.end(hand) {
                return false;
            }
        }
        true
    }

    fn kinds_of(&self, occupation: Occupation) -> Vec<String> {
        let own = self.services.iter();
        let own = own.filter(|service| service.occupation() == occupation);
        own.map(|service| service.capability().id).collect()
    }

    fn work(&self, hand: Hand, occupation: Occupation) {
        let own = self.services.iter();
        let own = own.filter(|service| service.occupation() == occupation);
        let own: Vec<_> = own
            .map(|service| (service.capability().id, service))
            .collect();
        let kinds: Vec<&str> = own.iter().map(|(kind, _)| kind.as_str()).collect();
        let Some(mut ear) = self.host.upgrade().map(|host| host.ear_for_executors()) else {
            return;
        };
        while !self.is_over() {
            let Some(host) = self.host.upgrade() else {
                return;
            };
            if !self.hand_in_held((hand, occupation), &host) {
                return;
            }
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
            self.crew.begin(hand, &run);
            // Упасть служба может и не в расчёте: сверяя вход или готовя правку. Брошенную работу ядро закончит само, а поток нужен и
            // следующим.
            let working = AssertUnwindSafe(|| Arc::clone(service).work(&host, run, &self.tools));
            let held = catch_unwind(working).unwrap_or_default();
            lock(&self.held).extend(held.map(|held| (occupation, held)));
            if !self.crew.end(hand) {
                return;
            }
        }
    }

    /// Смотрит, все ли остановились, кому велели. Спит, пока никого не останавливают.
    fn watch(self: &Arc<Self>, mut ear: Ear) {
        let mut asleep = ASLEEP;
        let mut stuck: Vec<Occupation> = Vec::new();
        loop {
            ear.wait_for_news(asleep);
            if self.is_over() {
                return;
            }
            let looked = self.crew.look(Instant::now());
            let Some(host) = self.host.upgrade() else {
                return;
            };
            for job in looked.stuck {
                eprintln!("Работа {} не останавливается, и её больше не ждут", job.0);
                host.stop_waiting_for_job(job);
            }
            if let Err(error) = self.fill_places() {
                eprintln!("Новый поток на место зависшего не встал: {error}");
            }
            self.tell_who_serves(&host, &mut stuck);
            asleep = looked.again_in.unwrap_or(ASLEEP);
        }
    }

    /// Говорит ядру, за какие работы браться некому: очередь к ним кончается отказом, а не стоит вечно. Появились руки — берут снова. `stuck` — кого
    /// некому делать было в прошлый раз.
    fn tell_who_serves(&self, host: &Host, stuck: &mut Vec<Occupation>) {
        for occupation in self.crew.occupations() {
            let serves = self.crew.serves(*occupation);
            let was_stuck = stuck.contains(occupation);
            if serves != was_stuck {
                continue;
            }
            let kinds = self.kinds_of(*occupation);
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            if serves {
                stuck.retain(|own| own != occupation);
                host.take_jobs_again(&kinds);
            } else {
                stuck.push(*occupation);
                host.turn_away_jobs(&kinds, &without_hands());
            }
        }
    }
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
        let ear = host.ear_for_executors();
        tools.attention.wakes(ear.waker());
        let occupations = Occupation::ALL.into_iter();
        let occupations = occupations.filter(|occupation| {
            let mut services = services.iter();
            services.any(|service| service.occupation() == *occupation)
        });
        let crew = Crew::new(staff, occupations.collect());
        let shared = Arc::new(Shared {
            host: host.weak(),
            services,
            tools,
            crew: Arc::new(crew),
            threads: Mutex::default(),
            held: Mutex::default(),
            waker: ear.waker(),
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
}

impl Drop for Row {
    /// Начатому велят остановиться, ждущее в очереди кончается, а готового больше не берут: документ к этому мигу уже записан.
    fn drop(&mut self) {
        self.shared.is_over.store(true, Ordering::Release);
        if let Some(host) = self.shared.host.upgrade() {
            let kinds: Vec<_> = self
                .shared
                .services
                .iter()
                .map(|own| own.capability().id)
                .collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            host.close_jobs(&kinds);
        }
        self.shared.waker.wake();
        // Смотритель сам ничего не ждёт. После него новых потоков не прибавится.
        if self.watch.take().is_some_and(|watch| watch.join().is_err()) {
            eprintln!("Смотритель ряда упал");
        }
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
        drop(held);
    }
}
