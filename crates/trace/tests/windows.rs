//! Время до и после события: снимок отдаёт ровно интервал, а собранное заранее не вытесняется.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, exactly_lost, open_recorder, step_index, write_steps};
use std::{
    thread::sleep,
    time::{Duration, Instant},
};
use trace::{
    Interval, Label, Level, Loss, LossReason, Lost, Moment, Record, Recorder, Snapshot, Subsystem,
    Whose, Window, Writer,
};

static BACKGROUND: Label = Label::thread(Subsystem::Jobs, "test.background");
static LONG_FRAME: Label = Label::new(Subsystem::Playback, Level::Events, "test.long_frame");

const APART: Duration = Duration::from_millis(5);

/// Памяти на сборку хватает заведомо.
const PLENTY: usize = 1 << 20;

fn indices(snapshot: &Snapshot) -> Vec<u64> {
    let steps = snapshot.records().filter(|record| record.is(&common::STEP));
    steps.map(|step| step_index(&step)).collect()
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
    let trigger = snapshot.records().find(|record| record.is(&LONG_FRAME));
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
    let mut capture = recorder.capture(window.around(mark), PLENTY).unwrap();
    capture.collect();
    assert!(!capture.is_finished(), "«после» ещё не наступило");
    let mut written = 10;
    while !capture.is_finished() {
        write_steps(&writer, written..written + 4);
        written += 4;
        sleep(Duration::from_millis(1));
        capture.collect();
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
    let interval = window.around(recorder.now());
    let mut capture = recorder.capture(interval, PLENTY).unwrap();
    write_steps(&writer, 0..100);
    capture.collect();
    write_steps(&writer, 100..150);
    capture.collect();
    let snapshot = capture.finish();
    assert!(
        !snapshot.is_finished(),
        "минута не прошла: снимок честно неполон"
    );
    let of_both_collections: Vec<u64> = (84..100).chain(134..150).collect();
    assert_eq!(indices(&snapshot), of_both_collections);
    let lost = exactly_lost(&snapshot.losses, Whose::Thread(writer.thread()));
    assert_eq!(lost, 150 - 32);
}

#[test]
fn records_displaced_after_the_window_are_not_blamed_on_it() {
    let recorder = open_recorder(1, 16);
    let writer = recorder.writer(&WORKER).unwrap();
    let window = Window {
        before: Duration::from_secs(1),
        after: Duration::from_millis(250),
    };
    let interval = window.around(recorder.now());
    let mut capture = recorder.capture(interval, PLENTY).unwrap();
    write_steps(&writer, 0..4);
    capture.collect();
    assert!(!capture.is_finished(), "окно ещё не кончилось");
    while recorder.now() <= interval.to {
        sleep(APART);
    }
    // Окно уже кончилось, а кольцо обернулось много раз.
    write_steps(&writer, 4..1004);
    capture.collect();
    let snapshot = capture.finish();
    assert!(snapshot.is_finished());
    assert_eq!(indices(&snapshot), [0, 1, 2, 3], "всё, что было в окне");
    // Когда именно писали вытесненное, по кольцу уже не узнать: точного числа у снимка нет.
    let losses: Vec<Lost> = snapshot.losses.iter().map(|loss| loss.records).collect();
    assert_eq!(losses, [Lost::AtMost(1000 - 16)]);
}

/// Память ровно под столько записей.
fn room_for(records: usize) -> usize {
    records * Snapshot::BYTES_PER_RECORD
}

#[test]
fn a_short_memory_keeps_the_event_and_names_what_did_not_fit() {
    const ROOM: usize = 10;
    let recorder = open_recorder(2, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let background = recorder.writer(&BACKGROUND).unwrap();
    // И до события, и после него пишут больше, чем уместится.
    write_steps(&background, 0..15);
    write_steps(&writer, 0..50);
    writer.event(&LONG_FRAME).send().unwrap();
    write_steps(&background, 15..30);
    let everything = recorder.last(Duration::from_secs(5));
    let trigger = everything.records().find(|record| record.is(&LONG_FRAME));
    let trigger = trigger.unwrap().written;
    let window = Window {
        before: Duration::from_secs(5),
        after: Duration::from_secs(5),
    };
    let whole = recorder.snapshot(window.around(trigger));
    assert_eq!(whole.losses, []);
    assert_eq!(whole.unabridged, whole.interval);

    let capture = recorder.capture(window.around(trigger), room_for(ROOM));
    let snapshot = capture.unwrap().finish();
    assert!(
        snapshot.records().any(|record| record.is(&LONG_FRAME)),
        "то, ради чего снимали, на месте"
    );
    // Остались ровно ближние к событию, и по порядку времени.
    let distance = |record: &Record| record.written.nanoseconds().abs_diff(trigger.nanoseconds());
    let mut by_distance: Vec<Record> = whole.records().collect();
    by_distance.sort_by_key(distance);
    let (near, far) = by_distance.split_at(ROOM);
    assert_eq!(snapshot.records().count(), ROOM);
    assert_eq!(
        snapshot.records().map(|record| distance(&record)).max(),
        near.iter().map(distance).max()
    );
    assert!(snapshot.records().is_sorted_by_key(|record| record.written));
    // О каждом потоке известно, сколько его записей не уместилось.
    let left_out = |of: &Writer, role| Loss {
        whose: Whose::Thread(of.thread()),
        role: Some(role),
        reason: LossReason::OverMemory,
        records: Lost::Exactly(
            far.iter()
                .filter(|record| record.thread == of.thread())
                .count() as u64,
        ),
    };
    assert_eq!(
        snapshot.losses,
        [
            left_out(&writer, &WORKER),
            left_out(&background, &BACKGROUND)
        ]
    );
    // Внутри названных пределов на месте каждая запись, а сразу за ними — уже нет.
    let written = |snapshot: &Snapshot, within: Interval| -> Vec<Moment> {
        let times = snapshot.records().map(|record| record.written);
        times.filter(|time| within.contains(*time)).collect()
    };
    let inside = snapshot.unabridged;
    assert!(inside.contains(trigger));
    assert_eq!(written(&snapshot, inside), written(&whole, inside));
    let wider = Interval {
        from: inside.from - Duration::from_nanos(1),
        to: inside.to + Duration::from_nanos(1),
        ..inside
    };
    assert_ne!(written(&snapshot, wider), written(&whole, wider));
}

#[test]
fn a_full_capture_gives_way_to_records_nearer_to_the_event() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 0..20);
    // Событие ещё впереди: чем запись новее, тем она к нему ближе.
    let ahead = recorder.now() + Duration::from_secs(60);
    let interval = Interval {
        from: ahead - Duration::from_secs(120),
        to: ahead,
        focus: ahead,
    };
    let mut capture = recorder.capture(interval, room_for(8)).unwrap();
    write_steps(&writer, 20..25);
    capture.collect();
    let snapshot = capture.finish();
    assert_eq!(indices(&snapshot), (17..25).collect::<Vec<_>>());
    let losses: Vec<_> = snapshot
        .losses
        .iter()
        .map(|loss| (loss.reason, loss.records))
        .collect();
    assert_eq!(losses, [(LossReason::OverMemory, Lost::Exactly(17))]);
}

#[test]
fn a_capture_without_memory_still_counts_what_happened() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 0..20);
    let window = Window {
        before: Duration::from_secs(5),
        after: Duration::ZERO,
    };
    let interval = window.around(recorder.now());
    let snapshot = recorder.capture(interval, 0).unwrap().finish();
    assert_eq!(snapshot.records().count(), 0);
    assert_eq!(snapshot.losses[0].records, Lost::Exactly(20));
}

#[test]
fn a_snapshot_does_not_blame_threads_that_left_before_its_window() {
    let recorder = open_recorder(1, 8);
    write_steps(&recorder.writer(&WORKER).unwrap(), 0..20);
    let writer = recorder.writer(&WORKER).unwrap();
    // Первый поток ушёл не позже, чем пришёл второй. Часы Windows шагают по 100 нс: без паузы приход и начало окна
    // попадают в один шаг, и журнал вправе сомневаться.
    sleep(APART);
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
