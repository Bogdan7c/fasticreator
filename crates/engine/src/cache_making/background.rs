//! Задания без ожидания: окно просит и раз в кадр спрашивает, как дела.
use super::{
    process::{Control, Minder, Stop, Wish, make},
    task::CacheTask,
};
use crate::{coder::Coder, helpers::Nurse};
use media_engine::playback::Wake;
use std::sync::{
    Arc,
    atomic::Ordering,
    mpsc::{Receiver, channel},
};

/// Кто выполняет задания.
pub trait CacheMaker {
    /// `coder` держат, пока процесс не выйдет: до этого не начнут ни экспорт, ни другой помощник.
    fn start(&mut self, task: CacheTask, coder: Coder) -> Box<dyn CacheRun>;
}

/// Одно идущее задание. Брошенное значение отменяет работу.
pub trait CacheRun {
    /// Следующее событие, если оно уже есть; никогда не ждёт.
    fn poll(&mut self) -> Option<CacheEvent>;
    /// Просит подождать или продолжать.
    fn hold(&mut self, is_held: bool);
}

#[derive(Debug, Clone, PartialEq)]
pub enum CacheEvent {
    /// Доля готового от 0 до 1.
    Progress(f32),
    Ended(Result<(), Stop>),
}

/// Настоящая работа: отдельный процесс и поток, который его ведёт.
pub struct ProcessMaker {
    /// Будит окно, когда есть новость.
    wake: Wake,
}

impl ProcessMaker {
    pub const fn new(wake: Wake) -> Self {
        Self { wake }
    }
}

impl CacheMaker for ProcessMaker {
    fn start(&mut self, task: CacheTask, coder: Coder) -> Box<dyn CacheRun> {
        let control = Arc::new(Control::default());
        let (sender, events) = channel();
        let wake = self.wake.clone();
        let minder = UntilAwaited {
            control: control.clone(),
            coder,
        };
        let failed = sender.clone();
        let work = move || {
            // Получателя нет, если работу уже бросили: рассказывать некому.
            let tell = |event| {
                if sender.send(event).is_ok() {
                    wake();
                }
            };
            let ended = make(&task, &minder, &mut |done| tell(CacheEvent::Progress(done)));
            drop(minder);
            let ended = ended.map_err(|stop| match stop {
                Stop::NotStarted(why) => Stop::from(format!("Cannot start: {why}")),
                stop => stop,
            });
            tell(CacheEvent::Ended(ended));
            // Работу могли и бросить: рассказывать некому, а кодер свободен, и ждать его больше незачем.
            wake();
        };
        let spawned = std::thread::Builder::new()
            .name("cache-making".into())
            .spawn(work);
        if let Err(error) = spawned {
            let stop = Stop::from(format!("Cannot start: {error}"));
            // Приёмник рядом, поэтому отправка всегда удаётся.
            let _ = failed.send(CacheEvent::Ended(Err(stop)));
        }
        Box::new(ProcessRun { control, events })
    }
}

/// Желания окна и одно своё: заказали видео — помощник уходит, не дожидаясь кадра.
struct UntilAwaited {
    control: Arc<Control>,
    coder: Coder,
}

impl Minder for UntilAwaited {
    fn nurse(&self) -> &dyn Nurse {
        self.control.nurse()
    }

    fn wish(&self) -> Wish {
        if self.coder.is_awaited() {
            Wish::Leave
        } else {
            self.control.wish()
        }
    }
}

struct ProcessRun {
    control: Arc<Control>,
    events: Receiver<CacheEvent>,
}

impl CacheRun for ProcessRun {
    fn poll(&mut self) -> Option<CacheEvent> {
        self.events.try_recv().ok()
    }

    fn hold(&mut self, is_held: bool) {
        self.control.hold.store(is_held, Ordering::Relaxed);
    }
}

impl Drop for ProcessRun {
    fn drop(&mut self) {
        self.control.cancel.store(true, Ordering::Relaxed);
    }
}

/// Исполнитель для проверок окна: события придумывает тест.
#[cfg(any(test, feature = "test-support"))]
pub mod fake {
    use super::*;
    use std::{
        sync::{Mutex, MutexGuard, PoisonError},
        time::Duration,
    };

    #[derive(Default)]
    pub struct FakeState {
        pub started: Vec<CacheTask>,
        pub events: Vec<CacheEvent>,
        /// Чем кончается любое дело, пока проверка ничего не придумала. `None` — ничем: ждут её слова.
        pub always: Option<Result<(), Stop>>,
        pub is_held: bool,
        pub dropped: usize,
        /// Дело начато, и конца ему ещё не сказали.
        pub is_busy: bool,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeMaker(Arc<Mutex<FakeState>>);

    impl FakeMaker {
        /// С любым делом справляется сразу.
        pub fn obedient() -> Self {
            let maker = Self::default();
            maker.state().always = Some(Ok(()));
            maker
        }

        fn begin(&self, task: CacheTask) {
            let mut state = self.state();
            state.started.push(task);
            state.is_busy = true;
        }

        /// Следующее, что придумала проверка.
        fn next(&self) -> Option<CacheEvent> {
            let mut state = self.state();
            let event = (!state.events.is_empty()).then(|| state.events.remove(0));
            let event = event.or_else(|| state.always.clone().map(CacheEvent::Ended));
            state.is_busy &= !matches!(event, Some(CacheEvent::Ended(_)));
            event
        }

        fn drops(&self) {
            let mut state = self.state();
            state.dropped += 1;
            state.is_busy = false;
        }

        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            // Упавшая проверка должна рассказать о себе, а не оборвать все остальные: брошенная работа спрашивает состояние и из `Drop`.
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl CacheMaker for FakeMaker {
        fn start(&mut self, task: CacheTask, coder: Coder) -> Box<dyn CacheRun> {
            self.begin(task);
            let coder = Arc::new(Mutex::new(Some(coder)));
            let watched = Arc::downgrade(&coder);
            let maker = self.clone();
            // Настоящего помощника ведёт свой поток, и видео он уступает сам: у свёрнутого окна кадров нет.
            std::thread::spawn(move || {
                while let Some(coder) = watched.upgrade() {
                    let mut coder = lock(&coder);
                    if coder.as_ref().is_none_or(Coder::is_awaited) {
                        return if coder.take().is_some() {
                            maker.drops();
                        };
                    }
                    drop(coder);
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            Box::new(FakeRun {
                maker: self.clone(),
                coder,
            })
        }
    }

    impl FakeMaker {
        /// То же дело, но ждут его здесь же: так зовут службы.
        pub fn make(
            &self,
            task: &CacheTask,
            minder: &dyn Minder,
            say: &mut dyn FnMut(f32),
        ) -> Result<(), Stop> {
            self.begin(task.clone());
            loop {
                let wish = minder.wish();
                if wish == Wish::Leave {
                    self.drops();
                    return Err(Stop::Cancelled);
                }
                self.state().is_held = wish == Wish::Hold;
                match self.next() {
                    Some(CacheEvent::Progress(done)) => say(done),
                    Some(CacheEvent::Ended(outcome)) => return outcome,
                    None if wish == Wish::Hold => minder.rests(),
                    None => std::thread::sleep(Duration::from_millis(1)),
                }
            }
        }
    }

    struct FakeRun {
        maker: FakeMaker,
        /// `None` — кодер отдали видео.
        coder: Arc<Mutex<Option<Coder>>>,
    }

    fn lock(coder: &Mutex<Option<Coder>>) -> MutexGuard<'_, Option<Coder>> {
        coder.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl CacheRun for FakeRun {
        fn poll(&mut self) -> Option<CacheEvent> {
            if lock(&self.coder).is_none() {
                return Some(CacheEvent::Ended(Err(Stop::Cancelled)));
            }
            self.maker.next()
        }

        fn hold(&mut self, is_held: bool) {
            self.maker.state().is_held = is_held;
        }
    }

    impl Drop for FakeRun {
        fn drop(&mut self) {
            if lock(&self.coder).take().is_some() {
                self.maker.drops();
            }
        }
    }
}
