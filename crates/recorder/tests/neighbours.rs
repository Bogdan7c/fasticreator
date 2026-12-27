//! Две программы и одна папка журнала: пишет одна, вторая ждёт своей очереди и говорит об этом.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FOLDER, PATIENCE, files_of, on_disk, stand, stand_on, steps, wait_until, write_steps,
};
use recorder::{
    DiskState, FlightRecorder, Folders, Journal, LossReason, LostRecords, Period, Ports, Settings,
};
use std::{fs, num::NonZeroUsize, path::Path, sync::Arc, time::Duration};
use trace::Recorder;

fn small() -> Settings {
    let mut settings = on_disk();
    settings.disk.quota_bytes = 256 << 10;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

#[test]
fn the_second_program_waits_for_its_turn_and_says_so() {
    let first = stand(small());
    let second = stand_on(small(), first.storages.clone());
    write_steps(&first.writer(), 0..10);
    first.flight.flush(PATIENCE);
    for portion in 0..60 {
        write_steps(&second.writer(), portion * 1000..(portion + 1) * 1000);
        second.flight.flush(PATIENCE);
        write_steps(
            &first.writer(),
            10 + portion * 1000..10 + (portion + 1) * 1000,
        );
        first.flight.flush(PATIENCE);
    }
    let peak = first.storages.peak(FOLDER) as u64;
    assert!(peak <= 256 << 10, "квота общая: {peak}");
    let status = second.flight.status();
    assert_eq!(status.disk.state, DiskState::FolderBusy);
    assert_eq!(status.disk.skipped_records, 60_000);
    assert!(status.is_recording() && status.memory.is_on);

    // Очистка от второго не трогает файл, в который пишет первый.
    second.flight.clear_disk();
    second.flight.flush(PATIENCE);
    write_steps(&first.writer(), 60_010..60_020);
    first.flight.flush(PATIENCE);
    let last = steps(&first.read_disk().0).last().copied();
    assert_eq!(last, Some(60_019));

    // Первый закончил — место его, и о пропущенном сказано в самом журнале.
    let storages = first.storages.clone();
    first.flight.stop();
    std::thread::sleep(Duration::from_millis(20));
    write_steps(&second.writer(), 60_000..60_005);
    second.flight.flush(PATIENCE);
    assert_eq!(second.flight.status().disk.state, DiskState::Writing);
    let (story, _) = second.read_disk();
    assert_eq!(steps(&story), (60_000..60_005).collect::<Vec<_>>());
    let told = story.losses().iter();
    let told: Vec<_> = told.map(|loss| (loss.reason, loss.records)).collect();
    assert_eq!(
        told,
        [(LossReason::FolderBusy, LostRecords::Exactly(60_000))]
    );
    assert!(!files_of(&storages, FOLDER).is_empty());
}

/// На настоящих файлах: замок держит система, и с концом пишущего он снимается сам.
#[test]
fn a_real_folder_has_one_writer() {
    let place = std::env::temp_dir().join(format!("recorder-neighbours-{}", std::process::id()));
    let start = |settings: Settings| {
        let journal = Recorder::new(settings.rings()).unwrap();
        let ports = Ports {
            storages: Arc::new(Folders),
            signals: common::signals(),
        };
        let (flight, _) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
        (journal, flight)
    };
    let mut settings = small();
    settings.disk.folder = Some(place.clone());
    let (journal, first) = start(settings.clone());
    let (other_journal, second) = start(settings);
    let writer = journal.writer(&common::WORKER).unwrap();
    let other = other_journal.writer(&common::WORKER).unwrap();
    write_steps(&writer, 0..200);
    first.flush(PATIENCE);
    write_steps(&other, 0..5);
    second.flush(PATIENCE);
    let busy = second.status().disk.state;
    second.clear_disk();
    write_steps(&writer, 200..210);
    first.flush(PATIENCE);
    let read = |flight: &FlightRecorder, folder: &Path| {
        let mut journal = Journal::open(&Folders, folder).unwrap();
        let sessions = journal.sessions().unwrap();
        let session = sessions.iter().find(|one| one.name == flight.session());
        let all = (Period::ALWAYS, NonZeroUsize::MAX);
        session.map(|session| steps(&journal.read(session, all.0, all.1).unwrap().0))
    };
    let of_first = read(&first, &place);
    first.stop();
    wait_until("папка досталась второму", || {
        write_steps(&other, 5..6);
        second.flush(PATIENCE);
        second.status().disk.state == DiskState::Writing
    });
    let of_second = read(&second, &place);
    second.stop();
    fs::remove_dir_all(&place).unwrap();
    assert_eq!(busy, DiskState::FolderBusy);
    assert_eq!(of_first, Some((0..210).collect()));
    assert!(of_second.is_some_and(|steps| steps.contains(&5)));
}
