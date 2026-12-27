//! Настройки: что из коробки, переживают ли файл и поправлены ли неразумные числа.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{DETAIL, STEP, quiet, stand, steps, write_steps};
use recorder::{Levels, Settings};
use std::time::{Duration, Instant};
use trace::{Level, Subsystem};

#[test]
fn out_of_the_box_events_are_kept_in_memory_and_nowhere_else() {
    let settings = Settings::default();
    assert!(settings.memory.enabled && !settings.disk.enabled && !settings.captures.enabled);
    let stand = stand(settings.clone());
    for subsystem in Subsystem::ALL {
        assert_eq!(stand.journal.level(*subsystem), Level::Events);
    }
    assert_eq!(settings.checked().1, [], "умолчания сами в своих пределах");
}

#[test]
fn settings_survive_the_file_they_are_kept_in() {
    let mut settings = Settings::default();
    settings
        .memory
        .levels
        .set(Subsystem::Decoding, Level::Trace);
    settings.disk.enabled = true;
    settings.disk.folder = Some("where/it lies".into());
    // «Никогда» у срока, который по умолчанию есть, обязано пережить файл.
    settings.disk.keep_for = None;
    settings.disk.stop_after = Some(Duration::from_secs(90));
    settings.triggers.long_frame.over = Duration::from_millis(41);
    settings.package.share.clear();
    let toml = toml::to_string(&settings).unwrap();
    assert_eq!(
        toml::from_str::<Settings>(&toml).unwrap(),
        settings,
        "{toml}"
    );
    let json = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), settings);
    let default = toml::to_string(&Settings::default()).unwrap();
    assert_eq!(
        toml::from_str::<Settings>(&default).unwrap(),
        Settings::default()
    );
}

#[test]
fn a_file_written_by_hand_is_read_in_full_or_refused_with_a_reason() {
    let partial = "[memory.levels]\neverywhere = \"telemetry\"\nsound = \"off\"\n\
                   [disk]\nkeep_ms = \"never\"\n";
    let settings: Settings = toml::from_str(partial).unwrap();
    assert_eq!(settings.memory.levels.of(Subsystem::Card), Level::Telemetry);
    assert_eq!(settings.memory.levels.of(Subsystem::Sound), Level::Off);
    assert_eq!(settings.disk.keep_for, None);
    assert_eq!(settings.triggers, Settings::default().triggers);
    for (wrong, named) in [
        ("[memory.levels]\neverywhere = \"loud\"", "loud"),
        ("[memory.levels]\nsound = \"off\"", "everywhere"),
        ("[disk]\nkeep_ms = \"sometimes\"", "sometimes"),
        ("[disk]\nqouta_bytes = 5", "qouta_bytes"),
    ] {
        let error = toml::from_str::<Settings>(wrong).unwrap_err().to_string();
        assert!(error.contains(named), "{wrong}: {error}");
    }
}

#[test]
fn silly_numbers_are_pulled_to_limits_and_named() {
    let mut settings = Settings::default();
    settings.memory.rings_bytes = 0;
    settings.memory.records_per_thread = u32::MAX;
    settings.memory.fragment_bytes = u64::MAX;
    settings.disk.quota_bytes = 1 << 20;
    settings.disk.segment_bytes = u64::MAX;
    settings.disk.block_bytes = u64::MAX;
    settings.disk.compression = 77;
    settings.pace.collect_every = Duration::ZERO;
    let (checked, corrections) = settings.clone().checked();
    let named: Vec<_> = corrections.iter().map(|one| one.setting).collect();
    assert_eq!(
        named,
        [
            "memory.rings_bytes",
            "memory.records_per_thread",
            "memory.fragment_bytes",
            "disk.segment_bytes",
            "disk.compression",
            "disk.block_bytes",
            "pace.collect_ms",
        ]
    );
    assert!(checked.memory.fragment_bytes <= checked.memory.pinned_bytes);
    assert!(checked.disk.segment_bytes * 4 <= checked.disk.quota_bytes);
    assert!(checked.disk.block_bytes * 4 <= checked.disk.segment_bytes);
    assert!(!checked.pace.collect_every.is_zero());
    assert_eq!(
        checked.clone().checked(),
        (checked, Vec::new()),
        "поправленное разумно"
    );
    // И журнал по таким настройкам заводится.
    assert!(trace::Recorder::new(settings.rings()).is_ok());
}

#[test]
fn each_subsystem_and_each_receiver_has_its_own_level() {
    let mut settings = quiet();
    settings.memory.levels = Levels::everywhere(Level::Off).with(Subsystem::Jobs, Level::Events);
    let stand = stand(settings.clone());
    let writer = stand.writer();
    write_steps(&writer, 0..2);
    writer.event(&DETAIL).send();
    let names = |stand: &common::Stand| -> Vec<String> {
        let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
        let entries = story.entries().iter();
        entries.map(|entry| entry.name().to_owned()).collect()
    };
    assert_eq!(names(&stand), [STEP.name(); 2]);

    // Меняется на ходу, без нового журнала.
    settings
        .memory
        .levels
        .set(Subsystem::Decoding, Level::Trace);
    let applied = stand.flight.apply(settings.clone());
    assert_eq!(
        (applied.corrections, applied.after_restart),
        (vec![], vec![])
    );
    writer.event(&DETAIL).send();
    assert_eq!(names(&stand), [STEP.name(), STEP.name(), DETAIL.name()]);

    settings.memory.records_per_thread = 4096;
    let applied = stand.flight.apply(settings.clone());
    assert_eq!(applied.after_restart, ["memory.records_per_thread"]);

    settings.memory.enabled = false;
    stand.flight.apply(settings);
    assert_eq!(
        stand.journal.level(Subsystem::Jobs),
        Level::Off,
        "некому писать"
    );
    assert!(stand.flight.remembered(Duration::from_secs(60)).is_err());
}

#[test]
fn memory_does_not_show_what_was_written_only_for_the_disk() {
    let mut settings = common::on_disk();
    settings.disk.levels = common::everything();
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..1);
    writer.event(&DETAIL).send();
    stand.flight.flush(common::PATIENCE);
    let (on_disk, _) = stand.read_disk();
    assert_eq!(on_disk.entries().len(), 2);
    let remembered = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    assert_eq!(steps(&remembered), [0]);
    assert_eq!(remembered.entries().len(), 1);
}

#[test]
fn the_disk_does_not_get_what_was_written_only_for_memory() {
    let mut settings = common::on_disk();
    settings.memory.levels = common::everything();
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..1);
    writer.event(&DETAIL).send();
    stand.flight.flush(common::PATIENCE);
    let (on_disk, _) = stand.read_disk();
    assert_eq!((steps(&on_disk), on_disk.entries().len()), (vec![0], 1));
    let remembered = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    assert_eq!(remembered.entries().len(), 2);
}

/// Событие уходит на диск само, но не раньше назначенного срока.
#[test]
fn records_reach_the_disk_within_the_asked_time() {
    let starts = |flush_every: Duration| {
        let mut settings = common::on_disk();
        settings.pace.collect_every = Duration::from_millis(5);
        settings.disk.flush_every = flush_every;
        let stand = stand(settings);
        write_steps(&stand.writer(), 0..3);
        stand
    };
    let began = Instant::now();
    let quick = starts(Duration::from_millis(10));
    common::wait_until("записи дошли сами", || {
        quick.flight.status().disk.written_records == 3
    });
    assert!(began.elapsed() < Duration::from_secs(5));
    let slow = starts(Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(slow.storages.names(common::FOLDER), Vec::<String>::new());
    slow.flight.flush(common::PATIENCE);
    assert_eq!(steps(&slow.read_disk().0), [0, 1, 2]);
}
