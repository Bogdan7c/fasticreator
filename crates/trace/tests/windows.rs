//! Время до и после события: снимок отдаёт ровно интервал, а собранное заранее не вытесняется.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, exactly_lost, open_recorder, step_index, write_steps};
use std::{
    thread::sleep,
    time::{Duration, Instant},
};
use trace::{
    Label, Level, Lost, Moment, Record, Recorder, Snapshot, Subsystem, Whose, Window, Writer,
};

static LONG_FRAME: Label = Label::new(Subsystem::Playback, Level::Events, "test.long_frame");

const APART: Duration = Duration::from_millis(5);

/// Памяти на сборку хватает заведомо.
const PLENTY: usize = 1 << 20;

fn indices(snapshot: &Snapshot) -> Vec<u64> {
    let steps = snapshot
        .records
        .iter()
        .filter(|record| record.is(&common::STEP));
    steps.map(step_index).collect()
}

/// Две записи, между соседними парами — пауза: границы окна проходят по паузам.
fn write_pair(recorder: &Recorder, writer: &Writer, first: u64) -> Moment {
    sleep(APART);
    let start = recorder.now();
    write_steps(writer, first..first + 2);
    start
}

#[test]
fn a_window_around_a_trigger_takes_only_its_interval() {
    let recorder = open_recorder(2, 256);
    let writer = recorder.writer(&WORKER).unwrap();
    let starts = [0, 2, 4].map(|first| write_pair(&recorder, &writer, first));
    sleep(APART);
    let mark = recorder.now();
    writer.event(&LONG_FRAME).send().unwrap();
    let later = [6, 8].map(|first| write_pair(&recorder, &writer, first));

    let window = Window {
        before: mark.since(starts[1]).unwrap(),
        after: later[1].since(mark).unwrap() - APART / 2,
    };
    let snapshot = recorder.snapshot(window.around(mark));
    assert_eq!(indices(&snapshot), [2, 3, 4, 5, 6, 7]);
    assert!(snapshot.is_finished());
    assert_eq!(snapshot.losses, []);
    let trigger = snapshot
        .records
        .iter()
        .find(|record| record.is(&LONG_FRAME));
    assert!(trigger.unwrap().written >= mark);

    // Полпаузы запаса: между двумя взглядами на часы время идёт.
    let last = recorder.last(recorder.now().since(later[0]).unwrap() + APART / 2);
    assert_eq!(indices(&last), [6, 7, 8, 9]);
}

#[test]
fn a_capture_started_at_the_trigger_keeps_what_the_ring_displaces_later() {
    let recorder = open_recorder(1, 16);
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 0..10);
    let mark = recorder.now();
    let window = Window {
        before: Duration::from_secs(5),
        after: Duration::from_millis(200),
    };
    let mut capture = recorder.capture(window.around(mark), PLENTY);
    assert!(!capture.collect().is_finished(), "«после» ещё не наступило");
    let mut written = 10;
    while !capture.collect().is_finished() {
        write_steps(&writer, written..written + 4);
        written += 4;
        sleep(Duration::from_millis(1));
    }
    let snapshot = capture.finish();
    let captured = indices(&snapshot);
    assert!(
        captured.len() > 32,
        "кольцо обернулось не один раз: {}",
        captured.len()
    );
    assert_eq!(captured, (0..captured.len() as u64).collect::<Vec<_>>());
    assert_eq!(snapshot.losses, []);

    // Тот же интервал, но снятый задним числом: начало уже вытеснено, и снимок об этом говорит.
    let late = recorder.snapshot(window.around(mark));
    assert!(indices(&late).len() < captured.len());
    let loss = late.losses[0];
    assert_eq!(loss.whose, Whose::Thread(writer.thread()));
    assert_eq!(loss.records, Lost::AtMost(written - 16));
}

#[test]
fn records_displaced_between_collections_are_counted() {
    let recorder = open_recorder(1, 16);
    let writer = recorder.writer(&WORKER).unwrap();
    let window = Window {
        before: Duration::ZERO,
        after: Duration::from_secs(60),
    };
    let mut capture = recorder.capture(window.around(recorder.now()), PLENTY);
    write_steps(&writer, 0..100);
    assert_eq!(capture.collect().records.len(), 16);
    write_steps(&writer, 100..150);
    capture.collect();
    let snapshot = capture.finish();
    assert!(
        !snapshot.is_finished(),
        "минута не прошла: снимок честно неполон"
    );
    assert_eq!(snapshot.records.len(), 32);
    let lost = exactly_lost(&snapshot.losses, Whose::Thread(writer.thread()));
    assert_eq!(lost, 150 - 32);
}

#[test]
fn a_capture_never_outgrows_the_memory_it_was_given() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let window = Window {
        before: Duration::from_secs(5),
        after: Duration::ZERO,
    };
    write_steps(&writer, 0..50);
    let room_for_ten = size_of::<Record>() * 10;
    let capture = recorder.capture(window.around(recorder.now()), room_for_ten);
    let snapshot = capture.finish();
    assert_eq!(indices(&snapshot), (0..10).collect::<Vec<_>>());
    assert_eq!(snapshot.over_limit, 40);
    assert!(
        snapshot.records.capacity() <= 10,
        "и запасного места не взято"
    );
}

#[test]
fn a_snapshot_does_not_blame_threads_that_left_before_its_window() {
    let recorder = open_recorder(1, 8);
    write_steps(&recorder.writer(&WORKER).unwrap(), 0..20);
    sleep(APART);
    let writer = recorder.writer(&WORKER).unwrap();
    let start = recorder.now();
    write_steps(&writer, 20..40);
    let window = Window {
        before: Duration::ZERO,
        after: Duration::from_secs(1),
    };
    let snapshot = recorder.snapshot(window.around(start));
    assert_eq!(indices(&snapshot), (32..40).collect::<Vec<_>>());
    let [loss] = snapshot.losses[..] else {
        panic!("первый поток ушёл до окна: {:?}", snapshot.losses);
    };
    assert_eq!(loss.whose, Whose::Thread(writer.thread()));
    assert_eq!(loss.records, Lost::AtMost(12));
}

#[test]
fn a_moment_taken_before_the_journal_started_is_negative_and_not_zero() {
    let earlier = Instant::now();
    sleep(APART);
    let recorder = open_recorder(1, 8);
    let moment = recorder.moment(earlier);
    assert!(moment.nanoseconds() <= -(APART.as_nanos() as i64));
    assert!(recorder.now().since(moment).unwrap() >= APART);
    assert_eq!(moment.since(recorder.now()), None);
}
