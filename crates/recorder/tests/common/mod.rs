//! Общее для проверок рекордера: метки, рекордер нужного размера и хранилище в памяти, у которого можно
//! отнять место, скорость и исправность.
#![allow(dead_code, unused_imports)]
// Каждая проверка собирается отдельно и берёт отсюда своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod storage;

pub use storage::{FakeStorages, files_of};

use recorder::{
    Entry, FileCheck, FlightRecorder, Journal, Levels, Page, Period, Ports, Query, Reading,
    Settings, Signal, Story, TriggerKind,
};
use std::{
    num::NonZeroUsize,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use trace::{Label, Level, Recorder, Subsystem, Value, Writer};

pub static WORKER: Label = Label::thread(Subsystem::Jobs, "test.worker");
pub static STEP: Label =
    Label::new(Subsystem::Jobs, Level::Events, "test.step").with_values(&["index"]);
pub static DETAIL: Label =
    Label::new(Subsystem::Decoding, Level::Trace, "test.detail").with_values(&["index"]);
pub static FAILED: Label = Label::new(Subsystem::Files, Level::Events, "test.failed");
pub static FRAME_SHOWN: Label =
    Label::new(Subsystem::Playback, Level::Events, "test.frame_shown").with_values(&["late_by"]);
pub static SOUND_DRIFT: Label =
    Label::new(Subsystem::Synchronization, Level::Events, "test.drift").with_values(&["by"]);
pub static MEMORY_USED: Label =
    Label::new(Subsystem::Memory, Level::Events, "test.memory").with_values(&["used"]);
pub static CARD_LOST: Label = Label::new(Subsystem::Card, Level::Events, "test.card_lost");

pub const FOLDER: &str = "journal";
/// Дольше исправная машина не думает; ждёт этого только сломанная проверка.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub fn signals() -> Vec<Signal> {
    let signal = |kind, label, reading| Signal {
        kind,
        label,
        reading,
    };
    vec![
        signal(TriggerKind::Error, &FAILED, Reading::Occurrence),
        signal(
            TriggerKind::LongFrame,
            &FRAME_SHOWN,
            Reading::Value("late_by"),
        ),
        signal(
            TriggerKind::Desynchronization,
            &SOUND_DRIFT,
            Reading::Value("by"),
        ),
        signal(
            TriggerKind::MemoryShortage,
            &MEMORY_USED,
            Reading::Value("used"),
        ),
        signal(TriggerKind::DeviceLost, &CARD_LOST, Reading::Occurrence),
    ]
}

/// Настройки, при которых сам рекордер молчит, пока его не позовёт проверка.
pub fn quiet() -> Settings {
    let mut settings = Settings::default();
    settings.pace.collect_every = Duration::from_secs(5);
    settings.pace.close_within = PATIENCE;
    settings.triggers.before = Duration::from_secs(60);
    settings.triggers.after = Duration::ZERO;
    settings
}

/// То же, но пишет и на диск.
pub fn on_disk() -> Settings {
    let mut settings = quiet();
    settings.disk.enabled = true;
    settings.disk.folder = Some(FOLDER.into());
    settings.disk.flush_every = Duration::from_secs(60);
    settings.disk.retry_after = Duration::from_millis(10);
    settings
}

pub struct Stand {
    pub journal: Recorder,
    pub flight: FlightRecorder,
    pub storages: FakeStorages,
}

pub fn stand(settings: Settings) -> Stand {
    stand_on(settings, FakeStorages::default())
}

pub fn stand_on(settings: Settings, storages: FakeStorages) -> Stand {
    let journal = Recorder::new(settings.rings()).unwrap();
    let ports = Ports {
        storages: Arc::new(storages.clone()),
        signals: signals(),
    };
    let (flight, corrections) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
    assert_eq!(corrections, [], "проверка просит разумное");
    Stand {
        journal,
        flight,
        storages,
    }
}

impl Stand {
    pub fn writer(&self) -> Writer {
        self.journal.writer(&WORKER).unwrap()
    }

    /// Записи нынешнего запуска, уже дошедшие до диска.
    pub fn read_disk(&self) -> (Story, Vec<FileCheck>) {
        read_session(&self.storages, self.flight.session())
    }
}

pub fn read_session(storages: &FakeStorages, name: &str) -> (Story, Vec<FileCheck>) {
    let mut journal = Journal::open(storages, Path::new(FOLDER)).unwrap();
    let sessions = journal.sessions().unwrap();
    let session = sessions
        .iter()
        .find(|session| session.name == name)
        .expect("запуск есть в журнале");
    journal
        .read(session, Period::ALWAYS, NonZeroUsize::MAX)
        .unwrap()
}

pub fn write_steps(writer: &Writer, indices: std::ops::Range<u64>) {
    for index in indices {
        writer.event(&STEP).value(Value::count(index)).send();
    }
}

pub fn index_of(entry: &Entry) -> u64 {
    match entry.value("index").unwrap().number {
        trace::Number::Whole(index) => u64::try_from(index).unwrap(),
        trace::Number::Real(_) => panic!("номер шага целый"),
    }
}

/// Номера шагов рассказа по порядку.
pub fn steps(story: &Story) -> Vec<u64> {
    let steps = story.entries().iter();
    steps
        .filter(|entry| entry.name() == STEP.name())
        .map(index_of)
        .collect()
}

pub fn all_on_one_page() -> Query {
    Query::everything(Page::first(NonZeroUsize::MAX))
}

pub fn everything() -> Levels {
    Levels::everywhere(Level::Trace)
}

/// Ждёт того, что делает другой поток.
pub fn wait_until(what: &str, mut is_done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !is_done() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
