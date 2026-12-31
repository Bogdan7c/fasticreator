//! Место на диске: квота держится в любой миг, старое уходит первым, закреплённое и чужое остаётся.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FOLDER, FakeStorages, PATIENCE, files_of, on_disk, read_session, stand, stand_on, steps,
    wait_until, write_steps,
};
use recorder::{DiskState, FragmentNotReady, Journal, LossReason, Period, Settings};
use std::{
    num::NonZeroUsize,
    path::Path,
    time::{Duration, SystemTime},
};
use trace::Window;

const QUOTA: u64 = 256 << 10;

fn small() -> Settings {
    let mut settings = on_disk();
    settings.disk.quota_bytes = QUOTA;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

/// Пишет порциями, чтобы ни очередь, ни кольца не переполнились.
fn pour(stand: &common::Stand, from: u64, portions: u64) -> u64 {
    let writer = stand.writer();
    for portion in 0..portions {
        write_steps(&writer, from + portion * 1000..from + (portion + 1) * 1000);
        stand.flight.flush(PATIENCE);
    }
    from + portions * 1000
}

#[test]
fn quota_is_kept_at_every_moment_and_the_newest_survives() {
    let stand = stand(small());
    let written = pour(&stand, 0, 60);
    let status = stand.flight.status().disk;
    assert!(
        status.written_bytes > QUOTA * 2,
        "проверка писала с запасом"
    );
    let peak = stand.storages.peak(FOLDER) as u64;
    assert!(peak <= QUOTA, "{peak}");
    assert!(peak > QUOTA / 2, "квотой пользуются: {peak}");
    assert!(status.removed_files > 0 && status.used_bytes <= QUOTA);
    let (story, checks) = stand.read_disk();
    let steps = steps(&story);
    assert_eq!(steps.last(), Some(&(written - 1)));
    let first = steps[0];
    assert_eq!(steps, (first..written).collect::<Vec<_>>(), "хвост без дыр");
    assert!(checks.len() > 1, "файлы сменяются по размеру");
}

#[test]
fn a_pinned_fragment_is_not_removed_until_released() {
    let mut settings = small();
    settings.memory.enabled = false;
    let stand = stand(settings);
    let marked = pour(&stand, 0, 2);
    let window = Window {
        before: Duration::from_secs(60),
        after: Duration::ZERO,
    };
    let id = stand.flight.pin(window).unwrap();
    let written = pour(&stand, marked, 60);
    let period = match stand.flight.fragment(id).map(drop).unwrap_err() {
        FragmentNotReady::OnDiskOnly(period) => period,
        other => panic!("память выключена: {other:?}"),
    };
    let (story, _) = stand.read_disk();
    let kept = steps(&story);
    let held = kept.iter().filter(|step| **step < marked).count() as u64;
    assert_eq!(held, marked, "закреплённое цело");
    assert!(story.fired().iter().any(|fired| period.contains(fired.at)));
    assert!(kept.contains(&(written - 1)), "и новое пишется");
    assert!(stand.storages.peak(FOLDER) as u64 <= QUOTA);

    assert!(stand.flight.release(id));
    pour(&stand, written, 60);
    let (story, _) = stand.read_disk();
    assert!(
        steps(&story)[0] > marked,
        "освобождённое ушло своим чередом"
    );
}

#[test]
fn when_everything_is_pinned_new_records_are_refused_openly() {
    let mut settings = small();
    settings.memory.enabled = false;
    let stand = stand(settings);
    let window = Window {
        before: Duration::from_secs(60),
        after: Duration::from_secs(60),
    };
    let id = stand.flight.pin(window).unwrap();
    let mut written = pour(&stand, 0, 60);
    // Последний хвостик мог и поместиться, но свободного от этого только меньше.
    wait_until("квота держит", || {
        written = pour(&stand, written, 1);
        stand.flight.status().disk.state == DiskState::QuotaHeld
    });
    assert!(stand.flight.status().disk.skipped_records > 0);
    assert!(stand.storages.peak(FOLDER) as u64 <= QUOTA);
    let (story, _) = stand.read_disk();
    assert_eq!(steps(&story)[0], 0, "закреплённое не тронуто");

    stand.flight.release(id);
    pour(&stand, written, 1);
    assert_eq!(stand.flight.status().disk.state, DiskState::Writing);
    let (story, _) = stand.read_disk();
    assert_eq!(steps(&story).last(), Some(&(written + 999)));
}

#[test]
fn old_runs_count_and_leave_first_but_other_files_are_not_touched() {
    let storages = FakeStorages::default();
    let now = SystemTime::now();
    let name = |run: u32| format!("{run:014}-1-1-000001.fcjournal");
    // Своим файл делает не только имя: начинается он как настоящая запись.
    let recorded = stand(small());
    pour(&recorded, 0, 1);
    let recorded = files_of(&recorded.storages, FOLDER).into_values().next();
    let recorded = recorded.unwrap();
    let signed = |length: usize| [&recorded[..40], &vec![0; length]].concat();
    for run in 1..=3 {
        storages.put(FOLDER, &name(run), signed(60 << 10), now);
    }
    let long_ago = now - Duration::from_secs(400 * 24 * 3600);
    storages.put(FOLDER, &name(4), signed(10), long_ago);
    storages.put(FOLDER, "diary.txt", vec![7; 300 << 10], long_ago);
    storages.forbid_removing(&name(1));
    let stand = stand_on(small(), storages);
    pour(&stand, 0, 1);
    let names = stand.storages.names(FOLDER);
    assert!(!names.contains(&name(4)), "срок вышел");
    assert!(names.contains(&name(2)) && names.contains(&"diary.txt".to_owned()));
    pour(&stand, 1000, 20);
    let names = stand.storages.names(FOLDER);
    assert!(!names.contains(&name(2)) && !names.contains(&name(3)));
    assert!(names.contains(&name(1)), "неудаляемый остался и учтён");
    let status = stand.flight.status().disk;
    assert!(status.stuck_files > 0, "и о нём сказано");
    let files = files_of(&stand.storages, FOLDER).into_iter();
    let own = files.filter(|(name, _)| name != "diary.txt");
    let own: usize = own.map(|(_, bytes)| bytes.len()).sum();
    assert_eq!(own as u64, status.used_bytes);
    assert!(own as u64 <= QUOTA);

    assert!(stand.flight.clear_disk());
    stand.flight.flush(PATIENCE);
    common::wait_until("папка очищена", || {
        stand.storages.names(FOLDER).len() == 3
    });
    assert!(
        stand
            .storages
            .names(FOLDER)
            .contains(&"diary.txt".to_owned())
    );
}

#[test]
fn a_file_is_changed_by_age_and_recording_stops_when_its_time_is_over() {
    let mut settings = on_disk();
    settings.disk.segment_length = Duration::from_secs(1);
    settings.disk.stop_after = Some(Duration::from_millis(2500));
    let stand = stand(settings.clone());
    let writer = stand.writer();
    write_steps(&writer, 0..1);
    stand.flight.flush(PATIENCE);
    std::thread::sleep(Duration::from_millis(1100));
    write_steps(&writer, 1..2);
    stand.flight.flush(PATIENCE);
    let (story, checks) = stand.read_disk();
    assert_eq!((steps(&story), checks.len()), (vec![0, 1], 2));
    assert!(checks[0].is_whole(), "прошлый файл закрыт как положено");
    common::wait_until("время записи вышло", || {
        stand.flight.collect_now();
        stand.flight.status().disk.state == DiskState::Finished
    });
    // Правка чужой ручки законченную запись не начинает заново.
    settings.triggers.pause = Duration::from_secs(1);
    stand.flight.apply(settings);
    write_steps(&writer, 2..3);
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.state, DiskState::Finished);
    let session = stand.flight.session().to_owned();
    assert_eq!(steps(&read_session(&stand.storages, &session).0), [0, 1]);
}

/// Новый приёмник ждёт, пока прежний допишет: иначе каждый считал бы квоту за себя.
#[test]
fn changing_settings_midway_loses_nothing_and_keeps_the_quota() {
    let mut settings = small();
    let stand = stand(settings.clone());
    stand.storages.set_delay(Duration::from_millis(1));
    let writer = stand.writer();
    let mut written = 0;
    for change in 0..6 {
        for _ in 0..50 {
            write_steps(&writer, written..written + 500);
            written += 500;
            stand.flight.collect_now();
        }
        settings.disk.compression = change % 2;
        stand.flight.apply(settings.clone());
    }
    stand.flight.flush(PATIENCE);
    let peak = stand.storages.peak(FOLDER) as u64;
    assert!(peak > QUOTA / 2 && peak <= QUOTA, "{peak}");
    let steps = steps(&stand.read_disk().0);
    assert_eq!(steps, (steps[0]..written).collect::<Vec<_>>());
}

/// Журнал читают, пока он пишется: файл, удалённый у читателя из-под рук, — потеря, а не отказ.
#[test]
fn a_file_removed_while_reading_is_a_loss_and_not_an_error() {
    let stand = stand(small());
    pour(&stand, 0, 10);
    let mut journal = Journal::open(&stand.storages, Path::new(FOLDER)).unwrap();
    let session = journal.sessions().unwrap().remove(0);
    let written = pour(&stand, 10_000, 60);
    let removed = &session.files[0].name;
    assert!(!stand.storages.names(FOLDER).contains(removed));
    let (story, _) = journal
        .read(&session, Period::ALWAYS, NonZeroUsize::MAX)
        .unwrap();
    assert!(
        story
            .losses()
            .iter()
            .any(|loss| loss.reason == LossReason::Removed)
    );
    assert!(!story.answer(&common::all_on_one_page()).is_complete);
    let (fresh, _) = stand.read_disk();
    assert_eq!(steps(&fresh).last(), Some(&(written - 1)));
}
