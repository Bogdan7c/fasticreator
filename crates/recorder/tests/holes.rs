//! Дыры в журнале на диске: удалённый файл и выключенный приёмник не выдаются за тишину в программе.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{FOLDER, PATIENCE, Stand, all_on_one_page, on_disk, stand, steps, write_steps};
use recorder::{Loss, LossReason, Period, Query, Settings, Story};
use std::time::Duration;
use trace::{Moment, Window};

fn small() -> Settings {
    let mut settings = on_disk();
    settings.memory.enabled = false;
    settings.disk.quota_bytes = 256 << 10;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

fn pour(stand: &Stand, from: u64, portions: u64) -> u64 {
    let writer = stand.writer();
    for portion in 0..portions {
        write_steps(&writer, from + portion * 1000..from + (portion + 1) * 1000);
        stand.flight.flush(PATIENCE);
    }
    from + portions * 1000
}

fn is_complete(story: &Story, from: Moment, to: Moment) -> bool {
    let during = Period { from, to };
    let query = Query {
        during,
        ..all_on_one_page()
    };
    story.answer(&query).is_complete
}

fn of_reason(story: &Story, reason: LossReason) -> Vec<&Loss> {
    let losses = story.losses().iter();
    losses.filter(|loss| loss.reason == reason).collect()
}

/// Где в рассказе пропущены шаги: последняя запись до дыры и первая после.
fn gap(story: &Story) -> [Moment; 2] {
    let entries = story.entries();
    let numbers = steps(story);
    let place = numbers.windows(2).position(|pair| pair[1] != pair[0] + 1);
    let place = place.expect("дыра есть");
    [entries[place].written, entries[place + 1].written]
}

#[test]
fn files_removed_between_pinned_and_new_ones_are_a_named_loss() {
    let stand = stand(small());
    let marked = pour(&stand, 0, 2);
    let window = Window {
        before: Duration::from_secs(60),
        after: Duration::ZERO,
    };
    stand.flight.pin(window).unwrap();
    let written = pour(&stand, marked, 60);
    let (story, _) = stand.read_disk();
    let [before, after] = gap(&story);
    let removed = of_reason(&story, LossReason::Removed);
    assert_eq!(removed.len(), 1, "{:?}", story.losses());
    let during = removed[0].during;
    assert!(during.from >= before && during.to <= after, "{during:?}");
    assert!(!story.answer(&all_on_one_page()).is_complete);
    // Уцелевшее по обе стороны дыры доказано по-прежнему.
    let entries = story.entries();
    assert!(is_complete(&story, entries[0].written, before));
    let last = entries.last().unwrap();
    assert_eq!(common::index_of(last), written - 1);
    assert!(is_complete(&story, after, last.written));
}

#[test]
fn the_removed_beginning_of_a_run_is_named() {
    let stand = stand(small());
    pour(&stand, 0, 40);
    let (story, _) = stand.read_disk();
    let first = story.entries()[0].written;
    assert!(steps(&story)[0] > 0, "начало ушло по квоте");
    let removed = of_reason(&story, LossReason::Removed);
    assert!(removed.len() == 1 && removed[0].during.to < first);
    assert!(!story.answer(&all_on_one_page()).is_complete);
    assert!(is_complete(
        &story,
        first,
        story.entries().last().unwrap().written
    ));
}

#[test]
fn time_with_the_disk_switched_off_is_not_silence() {
    let mut settings = on_disk();
    let stand = stand(settings.clone());
    let writer = stand.writer();
    write_steps(&writer, 0..10);
    stand.flight.flush(PATIENCE);
    // Тихо, но приёмник ещё включён: это время в дыру не входит.
    std::thread::sleep(Duration::from_millis(30));
    let quiet = stand.journal.now();
    std::thread::sleep(Duration::from_millis(5));
    settings.disk.enabled = false;
    stand.flight.apply(settings.clone());
    write_steps(&writer, 10..20);
    settings.disk.enabled = true;
    stand.flight.apply(settings);
    write_steps(&writer, 20..30);
    stand.flight.flush(PATIENCE);

    let (story, _) = stand.read_disk();
    let kept: Vec<u64> = (0..10).chain(20..30).collect();
    assert_eq!(steps(&story), kept);
    let [before, after] = gap(&story);
    let off = of_reason(&story, LossReason::NotRecorded);
    assert_eq!(off.len(), 1, "{:?}", story.losses());
    assert!(off[0].during.from > quiet && off[0].during.to <= after);
    assert!(!story.answer(&all_on_one_page()).is_complete);
    assert!(is_complete(&story, before, quiet));
    let now = story.entries().last().unwrap().written;
    assert!(is_complete(&story, after, now));
}

/// Настройки диска поменяли на ходу: приёмник другой, а время непрерывно.
#[test]
fn changing_a_setting_leaves_no_hole() {
    let mut settings = on_disk();
    let stand = stand(settings.clone());
    let writer = stand.writer();
    for change in 0..4 {
        write_steps(&writer, change * 5..change * 5 + 5);
        if change % 2 == 0 {
            stand.flight.flush(PATIENCE);
            std::thread::sleep(Duration::from_millis(3));
        }
        settings.disk.compression = change as u32;
        settings.disk.levels = if change == 1 {
            common::everything()
        } else {
            on_disk().disk.levels
        };
        stand.flight.apply(settings.clone());
    }
    write_steps(&writer, 20..25);
    stand.flight.flush(PATIENCE);
    let (story, checks) = stand.read_disk();
    assert!(checks.len() > 1, "приёмники и вправду менялись");
    assert_eq!(steps(&story), (0..25).collect::<Vec<_>>());
    assert_eq!(story.losses(), []);
    assert!(story.answer(&all_on_one_page()).is_complete);
}

/// Файл стёрли мимо рекордера — номера это выдают.
#[test]
fn a_file_deleted_by_hand_is_missed() {
    let stand = stand(small());
    pour(&stand, 0, 12);
    let names = stand.storages.names(FOLDER);
    assert!(names.len() >= 3, "{names:?}");
    stand.storages.delete(FOLDER, &names[1]);
    let (story, _) = stand.read_disk();
    let [before, after] = gap(&story);
    assert_eq!(of_reason(&story, LossReason::Removed).len(), 1);
    assert!(!is_complete(&story, before, after));
}

/// Вытесненное из колец раньше, чем диск его забрал, названо и в самом журнале, а не только в счётчике.
#[test]
fn what_the_rings_lost_is_told_by_the_file_too() {
    let mut settings = on_disk();
    settings.memory.records_per_thread = 64;
    let stand = stand(settings);
    write_steps(&stand.writer(), 0..1000);
    stand.flight.flush(PATIENCE);
    let (story, _) = stand.read_disk();
    let displaced: u64 = of_reason(&story, LossReason::Displaced)
        .iter()
        .map(|loss| match loss.records {
            recorder::LostRecords::Exactly(records) => records,
            other => panic!("потеря посчитана: {other:?}"),
        })
        .sum();
    assert_eq!(displaced, 1000 - steps(&story).len() as u64);
    assert_eq!(displaced, stand.flight.status().disk.displaced_records);
    assert!(displaced > 0 && !story.answer(&all_on_one_page()).is_complete);
}
