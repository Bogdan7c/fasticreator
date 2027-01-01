//! Пока в журнал не пишут, рекордер не просыпается вовсе. Говорит об этом сама система, а не часы: спящий поток не будят, как бы машина ни была занята.
//!
//! Проверка в этой программе одна: рекордеры соседних зовутся так же и считались бы вместе с этим.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{stand, write_steps};
use recorder::Settings;
use std::{thread::sleep, time::Duration};

/// За столько рекордер дочитывает последнее и засыпает.
const SETTLES: Duration = Duration::from_millis(500);
/// Прежний проход по часам успел бы за это время десять раз.
const WATCHED: Duration = Duration::from_secs(1);

/// Сколько раз поток рекордера засыпал и вытеснялся.
fn switches() -> u64 {
    let tasks = std::fs::read_dir("/proc/self/task").unwrap();
    let folders = tasks.map(|task| task.unwrap().path());
    let mut recorders = folders.filter(|folder| {
        let name = std::fs::read_to_string(folder.join("comm")).unwrap();
        name.trim_end() == "recorder"
    });
    let own = recorders.next().expect("поток рекордера");
    assert!(recorders.next().is_none(), "рекордер здесь один");
    let status = std::fs::read_to_string(own.join("status")).unwrap();
    let lines = status
        .lines()
        .filter(|line| line.contains("ctxt_switches:"));
    let counts = lines.map(|line| {
        line.split_whitespace()
            .last()
            .unwrap()
            .parse::<u64>()
            .unwrap()
    });
    counts.sum()
}

#[test]
fn a_silent_program_never_wakes_the_recorder() {
    let stand = stand(Settings::default());
    let writer = stand.writer();
    for round in 0..3 {
        write_steps(&writer, round..round + 1);
        sleep(SETTLES);
        let before = switches();
        sleep(WATCHED);
        assert_eq!(switches(), before, "писать нечего, а рекордер просыпался");
    }
    drop((writer, stand));
    records_nobody_needs_do_not_wake_it();
}

/// Ни диска, ни триггеров: записи ложатся в кольца, а забирать их некому и незачем.
fn records_nobody_needs_do_not_wake_it() {
    let mut settings = Settings::default();
    let triggers = &mut settings.triggers;
    triggers.error.enabled = false;
    triggers.long_frame.enabled = false;
    triggers.desynchronization.enabled = false;
    triggers.memory_shortage.enabled = false;
    triggers.device_lost.enabled = false;
    let stand = stand(settings);
    let writer = stand.writer();
    sleep(SETTLES);
    let before = switches();
    for round in 0..10 {
        write_steps(&writer, round..round + 1);
        sleep(WATCHED / 10);
    }
    assert_eq!(
        switches(),
        before,
        "записи никому не нужны, а рекордер просыпался"
    );
}
