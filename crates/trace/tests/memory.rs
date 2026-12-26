//! Предел памяти снимка: сколько отдали, столько он и занимает в самый тяжёлый миг, а не только под конец.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, open_recorder, write_steps};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    time::Duration,
};
use trace::{Interval, LossReason, Lost, NoMemory, Recorder, Snapshot, Start, Window, Writer};

thread_local! {
    /// Сколько поток держит сейчас и сколько держал самое большее.
    static HELD: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}

struct Weighing;

fn hold(bytes: isize) {
    HELD.set(HELD.get() + bytes);
    MOST.set(MOST.get().max(HELD.get()));
}

// SAFETY: вся работа отдана системному распределителю, счётчики памяти не касаются. Рост блока идёт через
// alloc и dealloc по умолчанию, поэтому старое и новое место считаются вместе.
unsafe impl GlobalAlloc for Weighing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        hold(layout.size() as isize);
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        hold(-(layout.size() as isize));
        // SAFETY: условия те же, что у вызвавшего.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Weighing = Weighing;

/// Самое большее, что поток держал за время работы сверх уже занятого.
fn most_held_in<Answer>(work: impl FnOnce() -> Answer) -> (usize, Answer) {
    let before = HELD.get();
    MOST.set(before);
    let answer = work();
    (usize::try_from(MOST.get() - before).unwrap(), answer)
}

/// Кроме самих записей чтению нужны места в кольцах, имена потоков и меток. От числа записей они не зависят.
const SERVICE_BYTES: usize = 16 * 1024;

const RECORDS: usize = 50_000;

fn full_recorder() -> (Recorder, Writer) {
    let recorder = open_recorder(1, RECORDS);
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 0..RECORDS as u64);
    (recorder, writer)
}

fn everything_until_now(recorder: &Recorder) -> Interval {
    let window = Window {
        before: Duration::from_secs(600),
        after: Duration::ZERO,
    };
    window.around(recorder.now())
}

#[test]
fn a_snapshot_of_the_whole_journal_takes_no_more_than_the_journal() {
    let (recorder, _writer) = full_recorder();
    let interval = everything_until_now(&recorder);
    let (most, snapshot) = most_held_in(|| recorder.snapshot(interval));
    assert_eq!(snapshot.records().count(), RECORDS);
    assert_eq!(snapshot.losses, []);
    let limit = recorder.status().memory_limit;
    assert!(most <= limit + SERVICE_BYTES, "{most} из {limit}");
}

#[test]
fn a_capture_stays_within_the_memory_it_was_given_while_it_reads() {
    const GIVEN: usize = 64 * 1024;
    let (recorder, writer) = full_recorder();
    let window = Window {
        before: Duration::from_secs(600),
        after: Duration::from_secs(600),
    };
    let interval = window.around(recorder.now());
    let (most, snapshot) = most_held_in(|| {
        let mut capture = recorder.capture(interval, GIVEN).unwrap();
        for _ in 0..3 {
            write_steps(&writer, 0..RECORDS as u64);
            capture.collect();
        }
        capture.finish()
    });
    assert!(most <= GIVEN + SERVICE_BYTES, "{most} из {GIVEN}");
    // Отданное при этом использовано целиком, а остальное посчитано.
    let kept = snapshot.records().count();
    assert!(kept * Snapshot::BYTES_PER_RECORD > GIVEN * 9 / 10, "{kept}");
    let [loss] = snapshot.losses[..] else {
        panic!("{:?}", snapshot.losses);
    };
    let not_kept = 4 * RECORDS - kept;
    assert_eq!(
        (loss.reason, loss.records),
        (LossReason::OverMemory, Lost::Exactly(not_kept as u64))
    );
}

#[test]
fn memory_that_does_not_exist_is_refused_and_not_promised() {
    let (recorder, _writer) = full_recorder();
    let refused = recorder.capture(everything_until_now(&recorder), usize::MAX);
    assert_eq!(
        refused.err(),
        Some(NoMemory {
            asked_bytes: usize::MAX
        })
    );
}

#[test]
fn a_reader_that_takes_records_one_by_one_holds_none_of_them() {
    let (recorder, _writer) = full_recorder();
    let mut reader = recorder.reader(Start::Beginning);
    let mut taken = 0;
    let (most, losses) = most_held_in(|| reader.read_each(|_| taken += 1));
    assert_eq!((taken, losses), (RECORDS, vec![]));
    assert!(most <= SERVICE_BYTES, "{most}");
}
