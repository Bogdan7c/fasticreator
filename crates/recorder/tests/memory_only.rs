//! Режим «только память»: на диске не появляется ничего, что бы ни случилось.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{CARD_LOST, FAILED, PATIENCE, quiet, signals, stand, steps, write_steps};
use recorder::{
    DiskState, FlightRecorder, Folders, Metric, Ports, Settled, Survival, TriggerKind,
    WhyUnavailable,
};
use std::{fs, sync::Arc, time::Duration};
use trace::{Recorder, Window};

/// Всё, что рекордер умеет без явной просьбы об экспорте.
fn live_through_everything(stand: &common::Stand) {
    let writer = stand.writer();
    write_steps(&writer, 0..5000);
    writer.event(&FAILED).send();
    writer.event(&CARD_LOST).send();
    stand.flight.trigger(TriggerKind::MemoryShortage);
    let window = Window {
        before: Duration::from_secs(5),
        after: Duration::ZERO,
    };
    let pinned = stand.flight.pin(window).unwrap();
    stand.flight.collect_now();
    assert!(!steps(&stand.flight.fragment(pinned).unwrap()).is_empty());
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    assert!(!stand.flight.clear_disk());
    assert!(stand.flight.release(pinned));
}

#[test]
fn storage_is_never_even_asked() {
    let mut settings = quiet();
    // Папка названа, но приёмник выключен: этого мало, чтобы её трогать.
    settings.disk.folder = Some(common::FOLDER.into());
    let stand = stand(settings.clone());
    live_through_everything(&stand);
    let status = stand.flight.status();
    assert_eq!(status.disk.state, DiskState::Off);
    assert!(status.is_recording() && status.memory.is_on);
    settings.triggers.pause = Duration::ZERO;
    settings.disk.survives = Survival::PowerLoss;
    stand.flight.apply(settings);
    live_through_everything(&stand);
    let storages = stand.storages.clone();
    assert_eq!(stand.flight.stop(), Settled::Everything);
    assert_eq!(storages.calls(), 0, "к хранилищу не обратились ни разу");
}

/// То же на настоящих файлах: пустая папка остаётся пустой, а названная папка журнала не появляется.
#[test]
fn nothing_appears_among_real_files() {
    let place = std::env::temp_dir().join(format!("recorder-memory-only-{}", std::process::id()));
    fs::create_dir_all(&place).unwrap();
    let mut settings = quiet();
    settings.disk.folder = Some(place.join("journal"));
    let journal = Recorder::new(settings.rings()).unwrap();
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: signals(),
    };
    let (flight, _) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
    let stand = common::Stand {
        journal,
        flight,
        storages: common::FakeStorages::default(),
    };
    live_through_everything(&stand);
    stand.flight.stop();
    let found = fs::read_dir(&place).unwrap().count();
    fs::remove_dir_all(&place).unwrap();
    assert_eq!(found, 0);
}

/// Даже полная память не повод уйти на диск.
#[test]
fn full_memory_refuses_and_says_so() {
    let mut settings = quiet();
    settings.memory.pinned_bytes = 64 << 10;
    settings.memory.fragment_bytes = 64 << 10;
    settings.disk.folder = Some(common::FOLDER.into());
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..2000);
    let window = Window {
        before: Duration::from_secs(60),
        after: Duration::ZERO,
    };
    let first = stand.flight.pin(window).unwrap();
    writer.event(&FAILED).send();
    // Фрагмент ещё собирается: память за ним числится вся.
    let refused = stand.flight.pin(window);
    assert_eq!(refused, Err(recorder::PinRefused::MemoryIsPinned));
    stand.flight.collect_now();
    let held = stand.flight.fragment(first).unwrap();
    assert_eq!(
        steps(&held).last(),
        Some(&1999),
        "остались ближние к событию"
    );
    assert!(!held.losses().is_empty(), "а о прочих сказано");
    let status = stand.flight.status();
    assert!(status.memory.pinned_bytes <= status.memory.pinned_limit);
    assert_eq!(stand.storages.calls(), 0);
}

#[test]
fn indicator_names_what_it_cannot_measure() {
    let stand = stand(quiet());
    let status = stand.flight.status();
    let why = |metric| {
        let mut unavailable = status.unavailable.iter();
        unavailable
            .find(|one| one.metric == metric)
            .map(|one| one.why)
    };
    assert_eq!(
        why(Metric::CostOnWriters),
        Some(WhyUnavailable::MeasuringCostsMore)
    );
    assert_eq!(why(Metric::FreeSpace), Some(WhyUnavailable::NothingWritten));
    assert_eq!(why(Metric::Rates), Some(WhyUnavailable::NotMeasuredYet));
    assert_eq!(
        why(Metric::DeviceTime),
        None,
        "часов устройств нет, и говорить не о чем"
    );
    assert!(!status.is_deep);
}
