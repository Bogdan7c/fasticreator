//! Диск медленный, зависший, полный, сломанный: пишущие и память этого не замечают, а пропуски названы.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FOLDER, FakeStorages, PATIENCE, all_on_one_page, on_disk, stand, stand_on, steps, wait_until,
    write_steps,
};
use recorder::{
    DiskState, LossReason, LostRecords, Settings, Settled, Story, Survival, WhyUnavailable,
};
use std::time::{Duration, Instant};

/// Блоки и очередь поменьше: беды наступают быстро.
fn tight() -> Settings {
    let mut settings = on_disk();
    settings.disk.quota_bytes = 1 << 20;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.queue_bytes = 32 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

fn lost(story: &Story, reason: LossReason) -> u64 {
    let losses = story.losses().iter();
    let of_reason = losses.filter(|loss| loss.reason == reason);
    of_reason
        .map(|loss| match loss.records {
            LostRecords::Exactly(records) => records,
            other => panic!("пропуски посчитаны точно: {other:?}"),
        })
        .sum()
}

#[test]
fn a_stuck_disk_stops_nobody_and_every_skipped_record_is_counted() {
    let stand = stand(tight());
    let writer = stand.writer();
    stand.storages.set_stuck(true);
    let mut written = 0;
    let began = Instant::now();
    while stand.flight.status().disk.state != DiskState::Behind {
        write_steps(&writer, written..written + 500);
        written += 500;
        stand.flight.collect_now();
        assert!(began.elapsed() < PATIENCE);
    }
    let status = stand.flight.status();
    assert!(status.disk.skipped_records > 0);
    assert!(
        status.disk.queued_bytes <= (32 + 5) << 10,
        "очередь не растёт: {}",
        status.disk.queued_bytes
    );
    let remembered = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    assert_eq!(
        steps(&remembered).last(),
        Some(&(written - 1)),
        "память жива"
    );

    stand.storages.set_stuck(false);
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    write_steps(&writer, written..written + 1);
    written += 1;
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    let status = stand.flight.status().disk;
    assert_eq!(status.state, DiskState::Writing, "догнал");
    let (story, _) = stand.read_disk();
    let skipped = lost(&story, LossReason::QueueFull);
    assert_eq!(skipped, status.skipped_records);
    assert_eq!(steps(&story).len() as u64 + skipped, written);
    assert!(!story.answer(&all_on_one_page()).is_complete);
}

#[test]
fn a_hung_disk_does_not_hold_the_exit() {
    let mut settings = tight();
    settings.pace.close_within = Duration::from_millis(50);
    let stand = stand(settings);
    write_steps(&stand.writer(), 0..10);
    stand.storages.set_stuck(true);
    let storages = stand.storages.clone();
    let began = Instant::now();
    assert_eq!(stand.flight.stop(), Settled::NotInTime);
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    storages.set_stuck(false);
}

#[test]
fn a_full_disk_is_a_state_and_recording_goes_on_when_room_appears() {
    let stand = stand(tight());
    let writer = stand.writer();
    write_steps(&writer, 0..10);
    stand.flight.flush(PATIENCE);
    let used = stand.storages.peak(FOLDER);
    // Следующий блок ляжет на диск частью.
    stand.storages.set_capacity(Some(used + 100));
    write_steps(&writer, 10..60);
    stand.flight.flush(PATIENCE);
    let status = stand.flight.status().disk;
    assert_eq!(status.state, DiskState::StorageFull);
    assert_eq!(status.skipped_records, 50);
    write_steps(&writer, 60..65);
    stand.flight.flush(PATIENCE);

    stand.storages.set_capacity(None);
    std::thread::sleep(Duration::from_millis(20));
    write_steps(&writer, 65..70);
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.state, DiskState::Writing);
    let (story, checks) = stand.read_disk();
    let expected: Vec<u64> = (0..10).chain(65..70).collect();
    assert_eq!(steps(&story), expected);
    assert_eq!(lost_or_cut(&story), 55);
    assert_eq!(checks.len(), 2, "после обрыва пишут в новый файл");
    assert_eq!(checks[0].faults.len(), 1, "оборванный хвост узнан");
}

/// Носитель полон с самого начала и надолго: попытки идут, а пустые файлы за ними не остаются.
#[test]
fn failed_attempts_leave_no_files_behind() {
    let stand = stand(tight());
    let writer = stand.writer();
    let attempts = |stand: &common::Stand, room: usize, from: u64| {
        stand.storages.set_capacity(Some(room));
        for step in from..from + 10 {
            write_steps(&writer, step..step + 1);
            stand.flight.flush(PATIENCE);
            assert_eq!(stand.flight.status().disk.state, DiskState::StorageFull);
            assert_eq!(stand.storages.names(FOLDER), Vec::<String>::new());
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    attempts(&stand, 0, 0);
    // Начало файла помещается, а первая глава — уже нет.
    attempts(&stand, 70, 10);
    stand.storages.set_capacity(None);
    write_steps(&writer, 20..25);
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.storages.names(FOLDER).len(), 1);
    let (story, _) = stand.read_disk();
    assert_eq!(steps(&story), (20..25).collect::<Vec<_>>());
    // Удалённых пустых файлов рассказ не оплакивает: в них ничего не было.
    let reasons: Vec<_> = story.losses().iter().map(|loss| loss.reason).collect();
    assert_eq!(reasons, [LossReason::StorageFailed]);
    assert_eq!(lost(&story, LossReason::StorageFailed), 20);
}

#[test]
fn blocks_wait_for_the_medium_only_when_asked() {
    let unsettled = |survives: Survival| {
        let mut settings = tight();
        settings.disk.survives = survives;
        let stand = stand(settings);
        for step in 0..3 {
            write_steps(&stand.writer(), step..step + 1);
            stand.flight.flush(PATIENCE);
        }
        (
            stand.storages.settles(),
            stand.storages.unsettled(FOLDER).len(),
        )
    };
    assert_eq!(unsettled(Survival::ProcessCrash), (0, 1));
    assert_eq!(unsettled(Survival::PowerLoss), (3, 0));
}

/// Посчитанные потери рядом с оборванным хвостом, о котором счёта нет.
fn lost_or_cut(story: &Story) -> u64 {
    let losses = story.losses().iter();
    losses
        .map(|loss| match (loss.reason, loss.records) {
            (LossReason::StorageFailed, LostRecords::Exactly(records)) => records,
            (LossReason::CutOff, LostRecords::Unknown) => 0,
            other => panic!("неожиданная потеря {other:?}"),
        })
        .sum()
}

#[test]
fn a_broken_storage_is_named_without_its_paths() {
    let storages = FakeStorages::default();
    storages.set_broken(true);
    let stand = stand_on(on_disk(), storages);
    write_steps(&stand.writer(), 0..3);
    stand.flight.flush(PATIENCE);
    let status = stand.flight.status();
    assert_eq!(status.disk.state, DiskState::Failed);
    let failure = status.disk.last_failure.clone().unwrap();
    assert!(!failure.contains("secret"), "{failure}");
    assert_eq!(
        steps(&stand.flight.remembered(PATIENCE).unwrap()),
        [0, 1, 2]
    );
    stand.storages.set_broken(false);
    std::thread::sleep(Duration::from_millis(20));
    write_steps(&stand.writer(), 3..4);
    stand.flight.flush(PATIENCE);
    let status = stand.flight.status();
    assert_eq!(status.disk.state, DiskState::Writing);
    let free = status.unavailable.iter();
    let whys: Vec<_> = free.map(|unavailable| unavailable.why).collect();
    assert!(whys.contains(&WhyUnavailable::StorageDoesNotSay));
}

#[test]
fn a_storage_that_panics_takes_only_the_disk_with_it() {
    let storages = FakeStorages::default();
    storages.set_panicking();
    let stand = stand_on(on_disk(), storages);
    let writer = stand.writer();
    write_steps(&writer, 0..3);
    stand.flight.flush(PATIENCE);
    wait_until("поток диска упал", || {
        stand.flight.status().disk.state == DiskState::Failed
    });
    write_steps(&writer, 3..5);
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.skipped_records, 2);
    assert_eq!(
        steps(&stand.flight.remembered(PATIENCE).unwrap()),
        [0, 1, 2, 3, 4]
    );
    assert_eq!(stand.flight.stop(), Settled::Everything);
}

#[test]
fn a_slow_disk_gets_everything_it_can_and_writers_do_not_feel_it() {
    let mut settings = tight();
    settings.pace.collect_every = Duration::from_millis(5);
    settings.disk.flush_every = Duration::from_millis(10);
    let stand = stand(settings);
    stand.storages.set_delay(Duration::from_millis(30));
    let writer = stand.writer();
    let mut lengths = Vec::new();
    for step in 0..200 {
        let began = Instant::now();
        write_steps(&writer, step..step + 1);
        lengths.push(began.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
    // Одно обращение к диску длится 30 мс; будь запись с ним связана, это было бы видно. Не самая долгая, а
    // девяносто девятая из ста: единичную мог задержать планировщик занятой машины.
    lengths.sort_unstable();
    assert!(lengths[198] < Duration::from_millis(30), "{lengths:?}");
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    let (story, _) = stand.read_disk();
    let told = steps(&story).len() as u64 + lost(&story, LossReason::QueueFull);
    assert_eq!(told, 200);
}
