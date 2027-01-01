//! Рекордер целиком: свой поток, который изредка забирает записи, и всё, что о нём можно попросить.
use crate::{
    captures::{CaptureRefused, CaptureStore, Captured},
    chapter::Opening,
    collector::{Collector, Left},
    coverage::FileNumber,
    disk::{DiskSink, Run, Watching, run_name},
    fragments::{FragmentId, FragmentNotReady, Holds, PinRefused},
    history::LevelHistory,
    package::{Draft, Evidence, unix_milliseconds},
    settings::{Correction, Settings},
    status::Status,
    storage::Storages,
    story::Story,
    trigger::{COLLECTOR, Fired, Pinned, Requests, Signal, TriggerKind, WhoCaptures},
};
use std::{
    collections::BTreeSet,
    fmt, io,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle, Thread},
    time::{Duration, Instant, SystemTime},
};
use trace::{Recorder, Window};

/// Что рекордеру приносит владелец программы.
pub struct Ports {
    /// Куда ложатся файлы. Обычные файлы — [`Folders`](crate::Folders).
    pub storages: Arc<dyn Storages>,
    /// Какие метки говорят о беде.
    pub signals: Vec<Signal>,
}

/// Чем кончилось применение настроек.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    /// Что подтянули к разумным пределам.
    pub corrections: Vec<Correction>,
    /// Эти настройки сработают при следующем запуске: кольца заводят один раз.
    pub after_restart: Vec<&'static str>,
}

/// Память выключена, и прошлого в ней нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryIsOff;

impl fmt::Display for MemoryIsOff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("запись в память выключена")
    }
}

impl std::error::Error for MemoryIsOff {}

/// Успел ли диск.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    Everything,
    /// Диск не успел за отведённое время: хвост мог не дойти.
    NotInTime,
}

struct Shared {
    recorder: Recorder,
    requests: Requests,
    captures: CaptureStore,
    /// Держит его один проход или одна просьба; диска под ним никто не ждёт и чужого не отпускает.
    collector: Mutex<Collector>,
    /// Состояние после последнего прохода: его отдают, пока идёт следующий.
    published: Mutex<Status>,
    settings: Mutex<Arc<Settings>>,
    history: Arc<Mutex<LevelHistory>>,
    opening: Opening,
    is_stopping: AtomicBool,
}

/// Проход обрывается только паникой в самом крейте. Собранное до неё остаётся читаемым, и это важнее.
pub(crate) fn locked<Guarded>(guarded: &Mutex<Guarded>) -> MutexGuard<'_, Guarded> {
    guarded.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Делает что-нибудь с рекордером и сразу обновляет состояние: спросивший после этого увидит новое. Всё, посреди чего могут
    /// закрепить фрагмент, идёт только сюда: здесь отпускают то, что отдал слушатель.
    fn act<Answer>(&self, act: impl FnOnce(&mut Collector) -> Answer) -> Answer {
        let mut collector = locked(&self.collector);
        let answer = act(&mut collector);
        self.captures.forget_released();
        *locked(&self.published) = collector.status(&self.requests, &self.captures);
        let left = collector.take_left();
        drop(collector);
        // Последняя ссылка на сессию могла остаться здесь, а сессия, закрываясь, вправе спросить и рекордер.
        drop(left);
        answer
    }
}

/// Чёрный ящик программы. Живёт столько же, сколько журнал [`trace`], с которого он читает.
pub struct FlightRecorder {
    shared: Arc<Shared>,
    session: Arc<str>,
    /// Кого будить. Отдельно от [`JoinHandle`]: будят его и после просьбы закончить.
    collector: Thread,
    thread: Option<JoinHandle<()>>,
}

impl FlightRecorder {
    /// Начинает запись с такими настройками. Уровни журнала с этого мига ставит рекордер.
    ///
    /// В режиме «только память» к хранилищу не обращается ни здесь, ни потом.
    pub fn start(
        recorder: Recorder,
        settings: Settings,
        ports: Ports,
    ) -> io::Result<(Self, Vec<Correction>)> {
        let (settings, corrections) = settings.checked();
        let settings = Arc::new(settings);
        let opening = Opening {
            moment: recorder.now(),
            unix_milliseconds: unix_milliseconds(SystemTime::now()),
        };
        let session = session_name(opening);
        let holds = Holds::default();
        let run = Run {
            storages: ports.storages,
            name: session.clone(),
            next_file: Arc::new(AtomicU64::new(FileNumber::FIRST.0)),
            opening,
            holds: holds.clone(),
            missed: Default::default(),
        };
        let requests = Requests::new();
        let captures = CaptureStore::new(&settings.captures, holds);
        let history = Arc::<Mutex<LevelHistory>>::default();
        let mut collector = Collector::new(
            recorder.clone(),
            run,
            ports.signals,
            settings.clone(),
            history.clone(),
        );
        collector.begin();
        let shared = Arc::new(Shared {
            published: Mutex::new(collector.status(&requests, &captures)),
            collector: Mutex::new(collector),
            settings: Mutex::new(settings),
            history,
            is_stopping: AtomicBool::new(false),
            recorder,
            requests,
            captures,
            opening,
        });
        let working = shared.clone();
        let thread = thread::Builder::new()
            .name("recorder".to_owned())
            .spawn(move || collect(&working))?;
        let flight = Self {
            shared,
            session,
            collector: thread.thread().clone(),
            thread: Some(thread),
        };
        Ok((flight, corrections))
    }

    /// Меняет настройки на ходу. Прежний приёмник на диске дописывает своё сам, его не ждут.
    pub fn apply(&self, settings: Settings) -> Applied {
        let (settings, corrections) = settings.checked();
        let settings = Arc::new(settings);
        let before = std::mem::replace(&mut *locked(&self.shared.settings), settings.clone());
        self.shared.act(|collector| {
            collector.apply(settings.clone());
            self.shared.captures.apply(&settings.captures);
        });
        self.collector.unpark();
        let (old, new) = (&before.memory, &settings.memory);
        let restarted = [
            (old.rings_bytes != new.rings_bytes, "memory.rings_bytes"),
            (
                old.records_per_thread != new.records_per_thread,
                "memory.records_per_thread",
            ),
        ];
        let after_restart = restarted
            .into_iter()
            .filter_map(|(is_changed, setting)| is_changed.then_some(setting));
        Applied {
            corrections,
            after_restart: after_restart.collect(),
        }
    }

    pub fn settings(&self) -> Arc<Settings> {
        locked(&self.shared.settings).clone()
    }

    /// Просит закрепить фрагмент вокруг этого мига. Годится для любого потока, даже для звука и картинки:
    /// не ждёт, не выделяет и не берёт замков. Чем кончилось, видно в [`status`](Self::status).
    pub fn trigger(&self, kind: TriggerKind) {
        self.shared.requests.ask(Fired {
            kind,
            at: self.shared.recorder.now(),
        });
        self.collector.unpark();
    }

    /// Закрепляет фрагмент сразу: к возврату прошлое уже забрано и не вытеснится. Для кнопки, а не для
    /// потока картинки: подождать может один проход рекордера.
    pub fn pin(&self, window: Window) -> Result<FragmentId, PinRefused> {
        self.pin_and_tell(window, WhoCaptures::TheListener)
    }

    /// То же, но снимать этот миг будет сам вызвавший: слушатель закреплений съёмки не начнёт.
    pub fn pin_to_capture(&self, window: Window) -> Result<FragmentId, PinRefused> {
        self.pin_and_tell(window, WhoCaptures::WhoeverPinned)
    }

    fn pin_and_tell(
        &self,
        window: Window,
        captures: WhoCaptures,
    ) -> Result<FragmentId, PinRefused> {
        let pinned = self.shared.act(|collector| collector.pin(window, captures));
        self.collector.unpark();
        pinned
    }

    /// Оставляет фрагмент до освобождения, даже если его завёл сам рекордер: место другому он больше не
    /// уступит. `false` — такого уже нет.
    pub fn keep(&self, id: FragmentId) -> bool {
        let is_kept = self.shared.act(|collector| collector.keep(id));
        // Отметка на диске могла не встать, и срок следующей попытки спящий рекордер ещё не знает.
        self.collector.unpark();
        is_kept
    }

    /// Освобождает фрагмент. `false` — такого уже нет.
    pub fn release(&self, id: FragmentId) -> bool {
        let is_released = self.shared.act(|collector| collector.release(id));
        self.collector.unpark();
        is_released
    }

    /// Отдаёт захваченный кусок на хранение в памяти. Он живёт, пока жив хоть один из `fragments`.
    pub fn keep_captured(
        &self,
        piece: Captured,
        fragments: &BTreeSet<FragmentId>,
    ) -> Result<(), CaptureRefused> {
        self.shared.captures.keep(piece, fragments)
    }

    /// Кому сказать о каждом закреплённом фрагменте. Зовут его посреди прохода рекордера: спрашивать рекордер и ждать там
    /// нельзя, только передать записку своему потоку. Второе слово отвечает, жив ли ещё фрагмент с таким номером.
    ///
    /// Взятое на время — ссылку, которая может оказаться последней, большие данные — слушатель не отпускает сам, а возвращает:
    /// рекордер отпустит это после прохода, когда его уже можно спрашивать.
    pub fn tell_pinned<Taken: Send + 'static>(
        &self,
        listener: impl Fn(Pinned, &dyn Fn(FragmentId) -> bool) -> Taken + Send + 'static,
    ) {
        let listener = move |pinned: Pinned, is_alive: &dyn Fn(FragmentId) -> bool| -> Left {
            Box::new(listener(pinned, is_alive))
        };
        let former = locked(&self.shared.collector).tell_pinned(Box::new(listener));
        drop(former);
    }

    /// Последние `length` времени из памяти.
    pub fn remembered(&self, length: Duration) -> Result<Story, MemoryIsOff> {
        let settings = self.settings();
        if !settings.memory.enabled {
            return Err(MemoryIsOff);
        }
        let snapshot = self.shared.recorder.last(length);
        let mut story = Story::of_snapshot(
            &snapshot,
            &settings.memory.levels,
            &locked(&self.shared.history),
        );
        story.set_opening(self.shared.opening);
        Ok(story)
    }

    pub fn fragment(&self, id: FragmentId) -> Result<Story, FragmentNotReady> {
        // Рассказ строится уже без замка: запись при этом не стоит.
        let ready = locked(&self.shared.collector).shelf.ready(id)?;
        let mut story = ready.story(&locked(&self.shared.history));
        story.set_opening(self.shared.opening);
        Ok(story)
    }

    /// Захваченное ради этого фрагмента, в порядке съёмки.
    pub fn captured(&self, id: FragmentId) -> Vec<Captured> {
        self.shared.captures.of(id)
    }

    /// Черновик пакета о закреплённом фрагменте вместе со всем, что ради него захватили.
    pub fn draft(&self, id: FragmentId, evidence: Arc<dyn Evidence>) -> Result<Draft, DraftError> {
        let story = self.fragment(id).map_err(DraftError::Fragment)?;
        let settings = self.settings();
        Draft::new(story, self.captured(id), evidence, &settings.package)
            .map_err(DraftError::Encoding)
    }

    /// Имя этого запуска в журнале на диске: [`Session::name`](crate::Session).
    pub fn session(&self) -> &str {
        &self.session
    }

    /// Отдаёт диску всё собранное и ждёт его не дольше `patience`.
    pub fn flush(&self, patience: Duration) -> Settled {
        let writing = self.shared.act(|collector| {
            collector.flush(&self.shared.requests);
            collector.writing()
        });
        // Ждут диск уже без замка: запись в память идёт дальше.
        let settled = settled(&writing, patience);
        // Записанное за время ожидания должно быть видно в состоянии.
        self.shared.act(|_| ());
        settled
    }

    /// Стирает прошлые файлы журнала, кроме нынешнего и закреплённых. Делает это поток диска. `false` —
    /// запись на диск выключена.
    pub fn clear_disk(&self) -> bool {
        let collector = locked(&self.shared.collector);
        collector.disk().map(DiskSink::clear).is_some()
    }

    /// Разрешает стереть момент, сбережённый в прошлый запуск: имя — из [`DiskStatus::kept_before`](crate::DiskStatus::kept_before).
    /// Сами файлы уходят потом, как и прочие: по квоте, сроку или уборке. `false` — такого не держат.
    pub fn forget_kept_before(&self, name: &str) -> bool {
        let collector = locked(&self.shared.collector);
        let disk = collector.disk();
        disk.is_some_and(|disk| disk.forget_kept_before(name))
    }

    /// Состояние сейчас, а посреди прохода — на конец прошлого: индикатор прохода не ждёт.
    pub fn status(&self) -> Status {
        let shared = &*self.shared;
        match shared.collector.try_lock() {
            Ok(collector) => collector.status(&shared.requests, &shared.captures),
            Err(TryLockError::Poisoned(collector)) => collector
                .into_inner()
                .status(&shared.requests, &shared.captures),
            Err(TryLockError::WouldBlock) => {
                let mut status = locked(&shared.published).clone();
                // Захваченное кладут и посреди прохода, а замок у него свой: занятое им место известно точно всегда.
                status.memory.captured_bytes = shared.captures.bytes();
                status
            }
        }
    }

    /// Делает проход прямо здесь, не дожидаясь потока рекордера.
    pub fn collect_now(&self) {
        self.shared
            .act(|collector| collector.turn(&self.shared.requests));
    }

    /// Заканчивает запись и ждёт диск не дольше, чем разрешено настройками.
    pub fn stop(mut self) -> Settled {
        self.finish()
    }

    fn finish(&mut self) -> Settled {
        let Some(thread) = self.thread.take() else {
            return Settled::Everything;
        };
        self.shared.is_stopping.store(true, Ordering::Release);
        self.collector.unpark();
        // Упавший поток уже закончил, а собранное до того всё равно отдаётся диску ниже.
        let _panicked = thread.join();
        let shared = &*self.shared;
        let writing = shared.act(|collector| collector.close(&shared.requests));
        settled(&writing, self.settings().pace.close_within)
    }
}

impl Drop for FlightRecorder {
    fn drop(&mut self) {
        self.finish();
    }
}

/// Ждёт всех пишущих не дольше `patience` на всех вместе.
fn settled(writing: &[Watching], patience: Duration) -> Settled {
    let began = Instant::now();
    let is_in_time = writing
        .iter()
        .all(|one| one.wait_until_idle(patience.saturating_sub(began.elapsed())));
    if is_in_time {
        Settled::Everything
    } else {
        Settled::NotInTime
    }
}

fn collect(shared: &Shared) {
    trace::name_thread(&COLLECTOR);
    while !shared.is_stopping.load(Ordering::Acquire) {
        let sleep = shared.act(|collector| {
            let rest = collector.turn(&shared.requests);
            collector.sleep_after(rest)
        });
        sleep.sleep();
    }
}

/// Имя этого запуска: одно на программу, даже если рекордеров в ней несколько.
fn session_name(opening: Opening) -> Arc<str> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    run_name(opening.unix_milliseconds, std::process::id(), number).into()
}

/// Почему черновика не вышло.
#[derive(Debug)]
pub enum DraftError {
    Fragment(FragmentNotReady),
    /// Записи не уложились в формат журнала.
    Encoding(io::Error),
}

impl fmt::Display for DraftError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fragment(error) => error.fmt(formatter),
            Self::Encoding(error) => write!(formatter, "записи не упаковались: {error}"),
        }
    }
}

impl std::error::Error for DraftError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Fragment(error) => Some(error),
            Self::Encoding(error) => Some(error),
        }
    }
}
