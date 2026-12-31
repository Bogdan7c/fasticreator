//! Триггеры: что срабатывает, что склеивается и что рекордер не принимает за беду.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    CARD_LOST, FAILED, FOLDER, FRAME_SHOWN, FakeStorages, MEMORY_USED, PATIENCE, SOUND_DRIFT,
    WORKER, on_disk, quiet, stand, steps, wait_until, write_steps,
};
use recorder::{
    Claim, FlightRecorder, FragmentNotReady, FragmentState, PinRefused, Ports, Reading, Signal,
    Sink, Storage, Storages, StoredFile, TriggerKind,
};
use std::{
    io::{self, Read, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use trace::{Label, Level, Recorder, Subsystem, Value, Window};

fn kinds(stand: &common::Stand) -> Vec<TriggerKind> {
    stand.flight.collect_now();
    let fragments = stand.flight.status().fragments;
    fragments
        .iter()
        .map(|fragment| fragment.fired.kind)
        .collect()
}

const fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

#[test]
fn each_trouble_is_recognised_at_its_own_threshold() {
    let mut settings = quiet();
    settings.triggers.before = ms(1);
    settings.triggers.pause = Duration::ZERO;
    settings.triggers.long_frame.over = ms(40);
    settings.triggers.desynchronization.over = ms(60);
    settings.triggers.memory_shortage.over_percent = 90;
    let stand = stand(settings.clone());
    let writer = stand.writer();
    let late = |length| {
        writer
            .event(&FRAME_SHOWN)
            .value(Value::duration(length))
            .send()
    };
    let drift = |ns: i64| {
        let drift = Value::new(trace::Number::Whole(ns), trace::Unit::Nanoseconds);
        writer.event(&SOUND_DRIFT).value(drift).send()
    };
    let used = |share| writer.event(&MEMORY_USED).value(Value::ratio(share)).send();
    late(ms(39));
    drift(-59_000_000);
    used(0.89);
    assert_eq!(kinds(&stand), [], "ниже порогов тихо");

    let mut expected = Vec::new();
    let mut check = |kind| {
        expected.push(kind);
        assert_eq!(kinds(&stand), expected);
        std::thread::sleep(ms(3));
    };
    late(ms(40));
    check(TriggerKind::LongFrame);
    drift(-60_000_000);
    check(TriggerKind::Desynchronization);
    used(0.9);
    check(TriggerKind::MemoryShortage);
    writer.event(&FAILED).send();
    check(TriggerKind::Error);
    writer.event(&CARD_LOST).send();
    check(TriggerKind::DeviceLost);
    stand.flight.trigger(TriggerKind::Manual);
    check(TriggerKind::Manual);

    settings.triggers.error.enabled = false;
    stand.flight.apply(settings);
    writer.event(&FAILED).send();
    assert_eq!(kinds(&stand).len(), 6, "выключенный не срабатывает");
}

#[test]
fn a_span_that_took_too_long_is_a_long_frame_too() {
    static FRAME: Label = Label::new(Subsystem::Playback, Level::Events, "test.whole_frame");
    let mut settings = quiet();
    settings.triggers.long_frame.over = ms(20);
    let journal = Recorder::new(settings.rings()).unwrap();
    let ports = Ports {
        storages: Arc::new(FakeStorages::default()),
        signals: vec![Signal {
            kind: TriggerKind::LongFrame,
            label: &FRAME,
            reading: Reading::SpanLength,
        }],
    };
    let (flight, _) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
    let writer = journal.writer(&WORKER).unwrap();
    let now = journal.now();
    writer.event(&FRAME).span(now, now + ms(19));
    flight.collect_now();
    assert!(flight.status().fragments.is_empty());
    let frame = writer.event(&FRAME).start();
    // Начало и конец приходят в разные проходы.
    flight.collect_now();
    std::thread::sleep(ms(21));
    frame.end();
    flight.collect_now();
    assert_eq!(flight.status().fragments.len(), 1);
}

#[test]
fn repeated_trouble_makes_one_fragment_and_a_count() {
    let mut settings = quiet();
    settings.triggers.pause = Duration::from_secs(60);
    let stand = stand(settings);
    let writer = stand.writer();
    for _ in 0..100 {
        writer.event(&FAILED).send();
    }
    stand.flight.collect_now();
    for _ in 0..50 {
        writer.event(&FAILED).send();
        stand.flight.collect_now();
    }
    let status = stand.flight.status();
    assert_eq!(status.fragments.len(), 1);
    assert_eq!(status.fragments[0].repeats, 149);
    assert_eq!(status.refused_fragments, 0);
    // Просьба человека не склеивается ни с чем.
    let window = Window {
        before: ms(10),
        after: Duration::ZERO,
    };
    stand.flight.pin(window).unwrap();
    stand.flight.pin(window).unwrap();
    assert_eq!(stand.flight.status().fragments.len(), 3);
}

#[test]
fn the_number_of_fragments_is_limited_and_release_makes_room() {
    let mut settings = quiet();
    settings.triggers.most_fragments = 2;
    let stand = stand(settings);
    let window = Window {
        before: ms(10),
        after: Duration::ZERO,
    };
    let first = stand.flight.pin(window).unwrap();
    stand.flight.pin(window).unwrap();
    assert_eq!(stand.flight.pin(window), Err(PinRefused::TooManyFragments));
    stand.writer().event(&CARD_LOST).send();
    stand.flight.collect_now();
    let status = stand.flight.status();
    // Беда внутри уже закреплённого времени новой не считается, а за ним — отказ с причиной.
    let told =
        status.refused_fragments + status.fragments.iter().map(|one| one.repeats).sum::<u64>();
    assert_eq!(told, 1);
    assert!(stand.flight.release(first) && !stand.flight.release(first));
    assert_eq!(
        stand.flight.fragment(first).map(drop),
        Err(FragmentNotReady::Unknown)
    );
    stand.flight.pin(window).unwrap();
}

#[test]
fn the_time_after_the_trouble_is_waited_for() {
    let mut settings = quiet();
    settings.triggers.after = ms(300);
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..3);
    writer.event(&FAILED).send();
    stand.flight.collect_now();
    let info = stand.flight.status().fragments.remove(0);
    assert_eq!(info.state, FragmentState::Collecting);
    let early = stand.flight.fragment(info.id).map(drop);
    assert_eq!(early, Err(FragmentNotReady::StillCollecting));
    write_steps(&writer, 3..5);
    std::thread::sleep(ms(320));
    write_steps(&writer, 5..6);
    wait_until("время после события вышло", || {
        stand.flight.collect_now();
        stand.flight.fragment(info.id).is_ok()
    });
    let story = stand.flight.fragment(info.id).unwrap();
    assert_eq!(
        steps(&story),
        [0, 1, 2, 3, 4],
        "позднее в фрагмент не входит"
    );
    assert!(story.answer(&common::all_on_one_page()).is_complete);
    assert_eq!(story.fired()[0].kind, TriggerKind::Error);
}

/// Поток рекордера сам, без просьб, замечает беду.
#[test]
fn trouble_is_noticed_without_being_asked() {
    let mut settings = quiet();
    settings.pace.collect_every = ms(5);
    let stand = stand(settings);
    stand.writer().event(&FAILED).send();
    wait_until("ошибка закреплена", || {
        !stand.flight.status().fragments.is_empty()
    });
}

/// Пока никому ничего не нужно, поток спит до зова: записи есть, а проходов нет.
#[test]
fn nobody_interested_means_no_work() {
    let mut settings = quiet();
    settings.pace.collect_every = ms(5);
    for trigger in [
        &mut settings.triggers.error.enabled,
        &mut settings.triggers.long_frame.enabled,
        &mut settings.triggers.desynchronization.enabled,
        &mut settings.triggers.memory_shortage.enabled,
        &mut settings.triggers.device_lost.enabled,
    ] {
        *trigger = false;
    }
    let stand = stand(settings);
    std::thread::sleep(ms(1300));
    // Скорость считает только проход, и за секунду их обязано было не быть.
    let status = stand.flight.status();
    assert_eq!(status.cost, recorder::Cost::default());
    let lacks = status
        .unavailable
        .iter()
        .any(|one| one.metric == recorder::Metric::Rates);
    assert!(lacks);
    // А просьба будит его.
    stand.flight.trigger(TriggerKind::Manual);
    wait_until("просьба услышана", || {
        !stand.flight.status().fragments.is_empty()
    });
}

/// Хранилище, которое само пишет в общий журнал о каждом своём шаге.
#[derive(Clone)]
struct Chatty(FakeStorages);

static CHATTER: Label = Label::new(Subsystem::Files, Level::Events, "test.storage_wrote");

struct ChattyFolder(Box<dyn Storage>);
struct ChattyFile(Box<dyn Sink>);

impl Write for ChattyFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        trace::event(&CHATTER)
            .value(Value::bytes(bytes.len() as u64))
            .send();
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Sink for ChattyFile {
    fn settle(&mut self) -> io::Result<()> {
        self.0.settle()
    }
}

impl Storage for ChattyFolder {
    fn claim(&mut self) -> io::Result<Claim> {
        self.0.claim()
    }

    fn files(&mut self) -> io::Result<Vec<StoredFile>> {
        self.0.files()
    }

    fn create(&mut self, name: &str) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(ChattyFile(self.0.create(name)?)))
    }

    fn open(&mut self, name: &str) -> io::Result<Box<dyn Read>> {
        self.0.open(name)
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.0.remove(name)
    }
}

impl Storages for Chatty {
    fn folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        Ok(Box::new(ChattyFolder(self.0.folder(path)?)))
    }

    fn is_taken(&self, path: &Path) -> io::Result<bool> {
        self.0.is_taken(path)
    }

    fn publish(&self, ready: &Path, target: &Path) -> io::Result<()> {
        self.0.publish(ready, target)
    }

    fn create_folder(&self, path: &Path) -> io::Result<Box<dyn Storage>> {
        Ok(Box::new(ChattyFolder(self.0.create_folder(path)?)))
    }

    fn remove_empty(&self, path: &Path) -> io::Result<()> {
        self.0.remove_empty(path)
    }
}

/// Запись на диск рождает событие, событие просится на диск — и так без конца. Здесь круг разорван, а беда
/// в самом хранилище не считается бедой программы.
#[test]
fn the_recorder_does_not_feed_on_itself() {
    let mut settings = on_disk();
    settings.pace.collect_every = ms(5);
    settings.disk.flush_every = ms(10);
    let journal = Recorder::new(settings.rings()).unwrap();
    trace::install(journal.clone()).unwrap();
    let storages = FakeStorages::default();
    let ports = Ports {
        storages: Arc::new(Chatty(storages.clone())),
        signals: vec![Signal {
            kind: TriggerKind::Error,
            label: &CHATTER,
            reading: Reading::Occurrence,
        }],
    };
    let (flight, _) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
    write_steps(&journal.writer(&WORKER).unwrap(), 0..3);
    wait_until("записано", || {
        flight.status().disk.written_records >= 3
    });
    std::thread::sleep(ms(50));
    let (chatter, bytes) = (journal.status().written - 3, storages.peak(FOLDER));
    assert!(chatter > 0, "хранилище и вправду пишет в журнал");
    std::thread::sleep(ms(300));
    assert_eq!(
        journal.status().written - 3,
        chatter,
        "новых событий сам себе не родил"
    );
    assert_eq!(storages.peak(FOLDER), bytes);
    assert!(flight.status().fragments.is_empty());
    // Но сами записи не потеряны: в памяти они есть, и на диск уйдут вместе с чужими.
    let story = flight.remembered(PATIENCE).unwrap();
    let own = story
        .entries()
        .iter()
        .filter(|entry| entry.name() == CHATTER.name());
    assert_eq!(own.count() as u64, chatter);
}
