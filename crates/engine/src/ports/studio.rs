//! Поток, в котором делают кадры или звук. Просьбы идут по одной, в порядке прихода, и ждать их может немного: лишним сразу
//! отвечают «занято».
//!
//! Уходя, студия никого не доделывает: ждущим отказ в тот же миг, а начатому велят перестать.
use super::workshop::Kit;
use kernel::reasons;
use protocol::{Refusal, RefusalCode};
use std::{
    collections::VecDeque,
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread::JoinHandle,
    time::Duration,
};

/// Дело мастера. Сам он живёт в своём потоке и никуда из него не уходит: внутри открытые файлы и рисовальщик.
pub(super) trait Craft: 'static {
    type Order: Send + 'static;
    /// Готовое: ресурс, который отдадут в аренду, или числа ответа.
    type Made: Send + 'static;

    /// `stop` поднимают, когда результата больше не ждут: клиент ушёл, лишился права, открыли другой проект или программа
    /// закрывается. Смотрят на него перед каждым дорогим шагом: [`go_on`].
    fn make(
        &mut self,
        order: Self::Order,
        kit: Kit,
        stop: &AtomicBool,
    ) -> Result<Self::Made, Refusal>;

    /// Давно ничего не просили: закрыть файлы и отдать память.
    fn rest(&mut self);
}

/// Стоит ли продолжать. Настоящую причину просившему назовёт ядро: оно и велело перестать.
pub(super) fn go_on(stop: &AtomicBool) -> Result<(), Refusal> {
    if stop.load(Ordering::Acquire) {
        return Err(closing());
    }
    Ok(())
}

struct Errand<C: Craft> {
    order: C::Order,
    kit: Kit,
    stop: Arc<AtomicBool>,
    answer: SyncSender<Result<C::Made, Refusal>>,
}

/// Чего ждут и что делают.
struct Desk<C: Craft> {
    waiting: VecDeque<Errand<C>>,
    /// Флаг того, что делают сейчас.
    making: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
    door: Door,
}

/// Берут ли сейчас просьбы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Door {
    Open,
    /// Программа, может быть, закрывается: никого не берут, но потом могут начать снова.
    Paused,
    /// Навсегда.
    Closed,
}

struct Shared<C: Craft> {
    desk: Mutex<Desk<C>>,
    moved: Condvar,
}

impl<C: Craft> Shared<C> {
    fn desk(&self) -> MutexGuard<'_, Desk<C>> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Studio<C: Craft> {
    name: &'static str,
    terms: Terms,
    hire: fn() -> C,
    shared: Arc<Shared<C>>,
}

/// Сколько просьб ждут своей очереди и когда мастеру пора отдохнуть.
#[derive(Clone, Copy)]
pub(super) struct Terms {
    pub waiting: NonZeroUsize,
    pub rest_after: Duration,
}

impl<C: Craft> Studio<C> {
    pub fn new(name: &'static str, terms: Terms, hire: fn() -> C) -> Self {
        Self {
            name,
            terms,
            hire,
            shared: Arc::new(Shared {
                desk: Mutex::new(Desk {
                    waiting: VecDeque::new(),
                    making: None,
                    thread: None,
                    door: Door::Open,
                }),
                moved: Condvar::new(),
            }),
        }
    }

    /// Ждёт, пока сделают. Зовут из потока клиента.
    pub fn make(
        &self,
        order: C::Order,
        kit: Kit,
        stop: &Arc<AtomicBool>,
    ) -> Result<C::Made, Refusal> {
        let (answer, made) = sync_channel(1);
        {
            let mut desk = self.shared.desk();
            if desk.door != Door::Open {
                return Err(closing());
            }
            if desk.waiting.len() >= self.terms.waiting.get() {
                return Err(Refusal::new(RefusalCode::Busy)
                    .because(reasons::ENGINE_BUSY)
                    .with("most", self.terms.waiting.get()));
            }
            if desk.thread.as_ref().is_none_or(JoinHandle::is_finished) {
                desk.thread = Some(self.start()?);
            }
            desk.waiting.push_back(Errand {
                order,
                kit,
                stop: Arc::clone(stop),
                answer,
            });
        }
        self.shared.moved.notify_all();
        // Поток, который пропал, ответа не оставил.
        made.recv().unwrap_or_else(|_| Err(fell()))
    }

    fn start(&self) -> Result<JoinHandle<()>, Refusal> {
        let (hire, rest_after) = (self.hire, self.terms.rest_after);
        let shared = Arc::clone(&self.shared);
        std::thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || work(hire, &shared, rest_after))
            .map_err(|error| {
                eprintln!("{}: поток не завёлся: {error}", self.name);
                fell()
            })
    }

    /// Пока ничего не делать. Ждущим отказ сразу, начатому — просьба перестать; новым тоже отказ. Никого не ждёт.
    pub fn pause(&self) {
        self.shut(Door::Paused);
    }

    /// Снова брать просьбы. Закрытую насовсем не откроет.
    pub fn resume(&self) {
        let mut desk = self.shared.desk();
        if desk.door == Door::Paused {
            desk.door = Door::Open;
        }
    }

    /// Больше ничего не делать. То же, что [`pause`](Self::pause), только навсегда и вместе с потоком: дожидаются одного
    /// начатого.
    pub fn close(&self) {
        self.shut(Door::Closed);
        let thread = self.shared.desk().thread.take();
        if let Some(thread) = thread
            && thread.join().is_err()
        {
            eprintln!("{}: поток упал", self.name);
        }
    }
}

impl<C: Craft> Studio<C> {
    fn shut(&self, door: Door) {
        let left = {
            let mut desk = self.shared.desk();
            if desk.door != Door::Closed {
                desk.door = door;
            }
            if let Some(making) = &desk.making {
                making.store(true, Ordering::Release);
            }
            std::mem::take(&mut desk.waiting)
        };
        self.shared.moved.notify_all();
        for errand in left {
            // Просивший мог уйти сам.
            let _ = errand.answer.send(Err(closing()));
        }
    }
}

impl<C: Craft> Drop for Studio<C> {
    fn drop(&mut self) {
        self.close();
    }
}

/// Поток уходит — ждать его больше некому: сам он или упал, просьбы без ответа не остаются.
struct Leaves<'a, C: Craft>(&'a Shared<C>);

impl<C: Craft> Drop for Leaves<'_, C> {
    fn drop(&mut self) {
        let left = {
            let mut desk = self.0.desk();
            desk.making = None;
            std::mem::take(&mut desk.waiting)
        };
        drop(left);
    }
}

fn work<C: Craft>(hire: fn() -> C, shared: &Shared<C>, rest_after: Duration) {
    let _leaves = Leaves(shared);
    let mut craft = hire();
    let mut is_resting = true;
    loop {
        let errand = match next_errand(shared, (!is_resting).then_some(rest_after)) {
            Next::Make(errand) => errand,
            Next::Rest => {
                craft.rest();
                is_resting = true;
                continue;
            }
            Next::Leave => return,
        };
        is_resting = false;
        let Errand {
            order,
            kit,
            stop,
            answer,
        } = *errand;
        let made = catch_unwind(AssertUnwindSafe(|| {
            // Пока просьба ждала, её могли и отменить.
            go_on(&stop)?;
            craft.make(order, kit, &stop)
        }));
        shared.desk().making = None;
        let made = made.unwrap_or_else(|_| {
            // Что осталось внутри упавшего, неизвестно: дальше работает новый.
            craft = hire();
            Err(fell())
        });
        // Просивший мог уйти: тогда сделанное тут же освобождается.
        let _ = answer.send(made);
    }
}

/// Что мастеру делать дальше.
enum Next<C: Craft> {
    Make(Box<Errand<C>>),
    /// За это время ничего не попросили.
    Rest,
    /// Студию закрыли.
    Leave,
}

/// Ждёт просьбы. `at_most` — сколько ждать, прежде чем отдохнуть; уже отдыхающий ждёт сколько угодно.
fn next_errand<C: Craft>(shared: &Shared<C>, at_most: Option<Duration>) -> Next<C> {
    let is_idle = |desk: &mut Desk<C>| desk.waiting.is_empty() && desk.door != Door::Closed;
    let desk = shared.desk();
    let mut desk = match at_most {
        Some(at_most) => {
            let waited = shared.moved.wait_timeout_while(desk, at_most, is_idle);
            waited.unwrap_or_else(PoisonError::into_inner).0
        }
        None => {
            let waited = shared.moved.wait_while(desk, is_idle);
            waited.unwrap_or_else(PoisonError::into_inner)
        }
    };
    if desk.door == Door::Closed {
        return Next::Leave;
    }
    let Some(errand) = desk.waiting.pop_front() else {
        return Next::Rest;
    };
    desk.making = Some(Arc::clone(&errand.stop));
    Next::Make(Box::new(errand))
}

fn closing() -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_CLOSING)
}

fn fell() -> Refusal {
    Refusal::new(RefusalCode::Failed)
        .because(reasons::ENGINE_FAILED)
        .with("why", "crashed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shelves::Shelves;
    use kernel::Supply;
    use media_engine::films::FilmStyle;
    use std::{sync::atomic::AtomicUsize, time::Instant};

    /// Дольше этого не ждут: проверка обязана упасть, а не зависнуть.
    const PATIENCE: Duration = Duration::from_secs(10);

    fn kit() -> Kit {
        Kit {
            gpu: media_engine::test_support::gpu(),
            shelves: Shelves::within("/nonexistent"),
            prepared: FilmStyle::default(),
        }
    }

    fn terms(waiting: usize) -> Terms {
        Terms {
            waiting: NonZeroUsize::new(waiting).unwrap(),
            rest_after: Duration::from_millis(5),
        }
    }

    fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
        let until = Instant::now() + PATIENCE;
        while !ready() {
            assert!(Instant::now() < until, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn reason(made: Result<Supply, Refusal>) -> (RefusalCode, Option<String>) {
        let refusal = made.map(drop).unwrap_err();
        (refusal.code, refusal.reason.map(String::from))
    }

    /// Сколько мастеров наняли, сколько раз они отдохнули и сколько ушло.
    static HIRED: AtomicUsize = AtomicUsize::new(0);
    static RESTED: AtomicUsize = AtomicUsize::new(0);
    static LEFT: AtomicUsize = AtomicUsize::new(0);

    struct Clumsy;

    impl Drop for Clumsy {
        fn drop(&mut self) {
            LEFT.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Craft for Clumsy {
        type Order = &'static str;
        type Made = Supply;

        fn make(&mut self, order: &'static str, _: Kit, _: &AtomicBool) -> Result<Supply, Refusal> {
            assert_ne!(order, "break", "упал намеренно");
            Err(Refusal::new(RefusalCode::NotFound).with("order", order))
        }

        fn rest(&mut self) {
            RESTED.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Мастер падает один раз, а просьбы после этого исполняет новый. Без дела он отдыхает, закрытый — не нанимается.
    #[test]
    fn a_fallen_craftsman_is_replaced_and_a_closed_studio_hires_nobody() {
        let kit = kit();
        let hire = || {
            HIRED.fetch_add(1, Ordering::SeqCst);
            Clumsy
        };
        let studio = Studio::new("test-studio", terms(4), hire);
        assert_eq!(
            HIRED.load(Ordering::SeqCst),
            0,
            "без просьб никого не нанимают"
        );
        let ask = |order| reason(studio.make(order, kit.clone(), &Arc::default()));
        let answered = (RefusalCode::NotFound, None);
        assert_eq!(ask("one"), answered);
        let fell = Some(reasons::ENGINE_FAILED.to_owned());
        assert_eq!(ask("break"), (RefusalCode::Failed, fell));
        assert_eq!(ask("two"), answered);
        assert_eq!(HIRED.load(Ordering::SeqCst), 2);
        wait_until("мастер отдыхает", || {
            RESTED.load(Ordering::SeqCst) > 0
        });
        assert_eq!(ask("three"), answered, "после отдыха работает прежний");
        studio.close();
        assert_eq!(
            LEFT.load(Ordering::SeqCst),
            2,
            "закрытая студия дождалась ухода"
        );
        let closing = (
            RefusalCode::Unavailable,
            Some(reasons::ENGINE_CLOSING.to_owned()),
        );
        assert_eq!(ask("late"), closing);
        assert_eq!(HIRED.load(Ordering::SeqCst), 2);
    }

    /// Мастер, который делает, пока ему не велят перестать. Считает, что начал, у каждой проверки своё.
    struct Patient;

    impl Craft for Patient {
        type Order = &'static AtomicUsize;
        type Made = Supply;

        fn make(
            &mut self,
            begun: &'static AtomicUsize,
            _: Kit,
            stop: &AtomicBool,
        ) -> Result<Supply, Refusal> {
            begun.fetch_add(1, Ordering::SeqCst);
            let until = Instant::now() + PATIENCE;
            loop {
                go_on(stop)?;
                assert!(Instant::now() < until, "перестать так и не велели");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn rest(&mut self) {}
    }

    fn waiting(studio: &Studio<Patient>) -> usize {
        studio.shared.desk().waiting.len()
    }

    /// Один кадр рисуют, другие ждут, а окно закрывают. Ждущим отказано, следующий не начат, начатый прерван.
    #[test]
    fn closing_waits_for_nothing_that_has_not_begun() {
        static BEGUN: AtomicUsize = AtomicUsize::new(0);
        let kit = kit();
        let studio = Studio::new("test-closing", terms(8), || Patient);
        std::thread::scope(|scope| {
            let ask = || reason(studio.make(&BEGUN, kit.clone(), &Arc::default()));
            let asked: Vec<_> = (0..4).map(|_| scope.spawn(ask)).collect();
            wait_until("одного начали, трое ждут", || {
                BEGUN.load(Ordering::SeqCst) == 1 && waiting(&studio) == 3
            });
            studio.close();
            for asked in asked {
                let closing = Some(reasons::ENGINE_CLOSING.to_owned());
                assert_eq!(asked.join().unwrap(), (RefusalCode::Unavailable, closing));
            }
        });
        assert_eq!(BEGUN.load(Ordering::SeqCst), 1, "начали следующий");
    }

    /// Программа собралась закрыться, но передумала. На это время никого не берут и начатое бросают, а потом всё как прежде: тем
    /// же потоком и тем же мастером.
    #[test]
    fn a_paused_studio_refuses_at_once_and_starts_again() {
        static BEGUN: AtomicUsize = AtomicUsize::new(0);
        let kit = kit();
        let studio = Studio::new("test-pause", terms(8), || Patient);
        let closing = (
            RefusalCode::Unavailable,
            Some(reasons::ENGINE_CLOSING.to_owned()),
        );
        std::thread::scope(|scope| {
            let ask = || reason(studio.make(&BEGUN, kit.clone(), &Arc::default()));
            for round in 1..=2 {
                let asked: Vec<_> = (0..3).map(|_| scope.spawn(ask)).collect();
                wait_until("одного начали, двое ждут", || {
                    BEGUN.load(Ordering::SeqCst) == round && waiting(&studio) == 2
                });
                studio.pause();
                for asked in asked {
                    assert_eq!(asked.join().unwrap(), closing);
                }
                assert_eq!(ask(), closing, "взяли на паузе");
                assert_eq!(BEGUN.load(Ordering::SeqCst), round, "начали следующий");
                studio.resume();
            }
            studio.close();
            studio.resume();
            assert_eq!(ask(), closing, "закрытую открыли снова");
        });
    }

    /// Ждать может немного: лишнему сразу говорят «занято», и повторить он может позже.
    #[test]
    fn the_queue_is_short_and_says_so() {
        static BEGUN: AtomicUsize = AtomicUsize::new(0);
        let kit = kit();
        let studio = Studio::new("test-queue", terms(1), || Patient);
        std::thread::scope(|scope| {
            let ask = || reason(studio.make(&BEGUN, kit.clone(), &Arc::default()));
            let first = scope.spawn(ask);
            wait_until("первого начали", || {
                BEGUN.load(Ordering::SeqCst) == 1
            });
            let second = scope.spawn(ask);
            wait_until("второй ждёт", || waiting(&studio) == 1);
            let busy = Some(reasons::ENGINE_BUSY.to_owned());
            assert_eq!(ask(), (RefusalCode::Busy, busy));
            studio.close();
            drop((first.join().unwrap(), second.join().unwrap()));
        });
    }

    /// Клиент ушёл: то, что он просил, прерывают, а то, до чего очередь не дошла, не начинают. Следующий своё получает.
    #[test]
    fn what_nobody_waits_for_is_not_made() {
        static GONE: AtomicUsize = AtomicUsize::new(0);
        static OTHER: AtomicUsize = AtomicUsize::new(0);
        let kit = kit();
        let studio = Studio::new("test-leaving", terms(8), || Patient);
        let (gone, other) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        std::thread::scope(|scope| {
            let ask = |begun, stop| {
                let (studio, kit) = (&studio, kit.clone());
                scope.spawn(move || reason(studio.make(begun, kit, stop)))
            };
            let first = ask(&GONE, &gone);
            wait_until("первого начали", || {
                GONE.load(Ordering::SeqCst) == 1
            });
            let second = ask(&GONE, &gone);
            wait_until("второй ждёт", || waiting(&studio) == 1);
            let last = ask(&OTHER, &other);
            wait_until("ждут двое", || waiting(&studio) == 2);
            gone.store(true, Ordering::SeqCst);
            wait_until("дошли до чужого", || {
                OTHER.load(Ordering::SeqCst) == 1
            });
            drop((first.join().unwrap(), second.join().unwrap()));
            assert_eq!(GONE.load(Ordering::SeqCst), 1, "ушедшему делали дальше");
            other.store(true, Ordering::SeqCst);
            drop(last.join().unwrap());
        });
    }
}
