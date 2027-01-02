//! Рекордер спит, пока писать нечего (`asleep.rs`), и ничего из-за этого не пропускает: ни беды, ни срока, когда собранное пора отдать диску.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{FAILED, FOLDER, on_disk, read_session, stand, steps, wait_until, write_steps};
use recorder::{DiskState, Settings};
use std::time::Duration;

/// Настройки, с которыми рекордер работает у человека: сроки в них настоящие.
fn usual() -> Settings {
    Settings::default()
}

#[test]
fn trouble_after_silence_is_still_caught() {
    let stand = stand(usual());
    let writer = stand.writer();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(stand.flight.status().fragments.len(), 0);
    writer.event(&FAILED).send();
    // Рекордер никто, кроме самой записи, не зовёт.
    wait_until("фрагмент вокруг беды", || {
        !stand.flight.status().fragments.is_empty()
    });
}

#[test]
fn what_was_collected_reaches_the_disk_though_nothing_else_happens() {
    let mut settings = on_disk();
    settings.pace.collect_every = usual().pace.collect_every;
    settings.disk.flush_every = Duration::from_millis(700);
    let stand = stand(settings);
    let writer = stand.writer();
    std::thread::sleep(Duration::from_millis(300));
    write_steps(&writer, 0..3);
    wait_until("глава на диске", || {
        !stand.storages.names(FOLDER).is_empty() && steps(&stand.read_disk().0) == [0, 1, 2]
    });
}

#[test]
fn recording_to_disk_ends_on_time_in_silence() {
    let mut settings = on_disk();
    settings.pace.collect_every = usual().pace.collect_every;
    settings.disk.stop_after = Some(Duration::from_millis(1_500));
    let stand = stand(settings);
    write_steps(&stand.writer(), 0..1);
    wait_until("время записи вышло", || {
        stand.flight.status().disk.state == DiskState::Finished
    });
    // Закончить запись и дописать файл — дела разных потоков.
    stand.flight.flush(common::PATIENCE);
    let session = stand.flight.session().to_owned();
    assert_eq!(steps(&read_session(&stand.storages, &session).0), [0]);
}

/// Пока рекордер спит, скорость записи не стоит на последнем шумном мгновении.
#[test]
fn the_rate_falls_to_nothing_in_silence() {
    let stand = stand(usual());
    let writer = stand.writer();
    wait_until("первого измерения", || {
        write_steps(&writer, 0..50);
        stand.flight.status().cost.records_per_second > 0
    });
    // Всплеск посреди следующего измерения, а за ним тишина: на всю её длину его не делят.
    std::thread::sleep(Duration::from_millis(300));
    write_steps(&writer, 0..5_000);
    wait_until("тишины", || {
        stand.flight.status().cost.records_per_second == 0
    });
}

/// Запись ушла в другую папку, и рекордер уснул без срока. Момент сберегли или отпустили, а отметку в прежней папке поставить не дали: к ней обязаны вернуться сами.
#[test]
fn a_mark_refused_in_silence_is_tried_again() {
    let mut settings = on_disk();
    settings.pace.collect_every = usual().pace.collect_every;
    settings.triggers.error.enabled = true;
    let stand = stand(settings.clone());
    stand.writer().event(&FAILED).send();
    wait_until("фрагмент вокруг беды", || {
        !stand.flight.status().fragments.is_empty()
    });
    let id = stand.flight.status().fragments[0].id;
    stand.flight.flush(common::PATIENCE);
    settings.disk.folder = Some("another".into());
    stand.flight.apply(settings);
    stand.flight.flush(common::PATIENCE);
    let is_marked = || {
        let names = stand.storages.names(FOLDER);
        names.iter().any(|name| name.ends_with(".fckept"))
    };
    let fall_asleep = || std::thread::sleep(Duration::from_millis(1_500));
    fall_asleep();
    stand.storages.forbid_creating(Some(".fckept"));
    assert!(stand.flight.keep(id));
    wait_until("отметку не дали поставить", || {
        !stand.flight.status().disk.unmarked.is_empty()
    });
    fall_asleep();
    stand.storages.forbid_creating(None);
    wait_until("отметка в прежней папке", is_marked);
}
