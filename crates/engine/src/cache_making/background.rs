//! Задания без ожидания: окно просит и раз в кадр спрашивает, как дела.
use super::{
    process::{Control, Stop, make},
    task::CacheTask,
};
use media_engine::playback::Wake;
use std::sync::{
    Arc,
    atomic::Ordering,
    mpsc::{Receiver, channel},
};

/// Кто выполняет задания.
pub trait CacheMaker {
    fn start(&mut self, task: CacheTask) -> Box<dyn CacheRun>;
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
    fn start(&mut self, task: CacheTask) -> Box<dyn CacheRun> {
        let control = Arc::new(Control::default());
        let (sender, events) = channel();
        let (own, wake) = (control.clone(), self.wake.clone());
        let failed = sender.clone();
        let work = move || {
            // Получателя нет, если работу уже бросили: рассказывать некому.
            let tell = |event| {
                if sender.send(event).is_ok() {
                    wake();
                }
            };
            let ended = make(&task, &own, &mut |done| tell(CacheEvent::Progress(done)));
            tell(CacheEvent::Ended(ended));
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
    use std::sync::{Mutex, MutexGuard, PoisonError};

    #[derive(Default)]
    pub struct FakeState {
        pub started: Vec<CacheTask>,
        pub events: Vec<CacheEvent>,
        pub is_held: bool,
        pub dropped: usize,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone, Default)]
    pub struct FakeMaker(Arc<Mutex<FakeState>>);

    impl FakeMaker {
        pub fn state(&self) -> MutexGuard<'_, FakeState> {
            // Упавшая проверка должна рассказать о себе, а не оборвать все остальные: брошенная работа спрашивает состояние и из `Drop`.
            self.0.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    impl CacheMaker for FakeMaker {
        fn start(&mut self, task: CacheTask) -> Box<dyn CacheRun> {
            self.state().started.push(task);
            Box::new(FakeRun(self.clone()))
        }
    }

    struct FakeRun(FakeMaker);

    impl CacheRun for FakeRun {
        fn poll(&mut self) -> Option<CacheEvent> {
            let mut state = self.0.state();
            (!state.events.is_empty()).then(|| state.events.remove(0))
        }

        fn hold(&mut self, is_held: bool) {
            self.0.state().is_held = is_held;
        }
    }

    impl Drop for FakeRun {
        fn drop(&mut self) {
            self.0.state().dropped += 1;
        }
    }
}
