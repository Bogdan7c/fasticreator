//! Поток и общий журнал: кольцо занимается само, освобождается с концом потока и достаётся ждущему.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{STEP, WORKER, open_recorder, step_index};
use std::{cell::RefCell, sync::mpsc, thread, time::Duration};
use trace::{AlreadyInstalled, FrameId, Label, LossReason, Lost, Start, Subsystem, Value, Whose};

static PICTURE: Label = Label::thread(Subsystem::Playback, "life.picture");

fn write_step(index: u64) -> Option<trace::EventId> {
    trace::event(&STEP).value(Value::count(index)).send()
}

/// Пишет в журнал из деструктора потока, когда своё кольцо поток уже отдал или вот-вот отдаст.
struct LastWords;

impl Drop for LastWords {
    fn drop(&mut self) {
        write_step(1000);
    }
}

thread_local! {
    static LAST_WORDS: RefCell<Option<LastWords>> = const { RefCell::new(None) };
}

/// Общий журнал один на процесс, поэтому вся его жизнь — в одной проверке.
#[test]
fn a_ring_goes_from_thread_to_thread_and_no_record_disappears_silently() {
    assert_eq!(write_step(0), None, "журнала ещё нет");
    trace::install(open_recorder(1, 1000)).unwrap();
    assert_eq!(trace::install(open_recorder(1, 8)), Err(AlreadyInstalled));
    let recorder = trace::installed().unwrap();
    let mut reader = recorder.reader(Start::Beginning);

    // Единственное кольцо занято: поток пишет в никуда, но каждая его запись посчитана.
    let holder = recorder.writer(&WORKER).unwrap();
    let (freed, when_freed) = mpsc::channel();
    let (refused, when_refused) = mpsc::channel();
    let waiting = thread::spawn(move || {
        trace::name_thread(&PICTURE);
        assert_eq!((0..7).filter_map(write_step).count(), 0);
        refused.send(()).unwrap();
        when_freed.recv().unwrap();
        assert_eq!(
            (7..10).filter_map(write_step).count(),
            3,
            "кольцо освободилось и досталось"
        );
    });
    when_refused.recv().unwrap();
    let batch = reader.read();
    let [loss] = batch.losses[..] else {
        panic!("одна потеря: {:?}", batch.losses);
    };
    assert_eq!(
        (loss.reason, loss.role, loss.records),
        (LossReason::NoRing, Some(&PICTURE), Lost::Exactly(7))
    );
    let refused_thread = loss.whose;
    drop(holder);
    freed.send(()).unwrap();
    waiting.join().unwrap();
    let batch = reader.read();
    assert_eq!(
        batch.records.iter().map(step_index).collect::<Vec<_>>(),
        [7, 8, 9]
    );
    assert!(
        batch
            .records
            .iter()
            .all(|record| record.role == Some(&PICTURE))
    );
    // Дождавшийся кольца — тот же поток под тем же номером.
    assert!(
        batch
            .records
            .iter()
            .all(|record| Whose::Thread(record.thread) == refused_thread)
    );
    assert_eq!(batch.losses, []);

    // Закончившийся поток кольцо вернул сам: следующие по очереди пишут в то же.
    for index in 10..60 {
        thread::spawn(move || write_step(index).unwrap())
            .join()
            .unwrap();
    }
    let batch = reader.read();
    assert_eq!(
        batch.records.iter().map(step_index).collect::<Vec<_>>(),
        (10..60).collect::<Vec<_>>()
    );
    let mut threads: Vec<_> = batch.records.iter().map(|record| record.thread).collect();
    threads.dedup();
    assert_eq!(threads.len(), 50, "у каждого потока свой номер");
    assert_eq!(recorder.status().threads_writing, 0);

    // Запись из деструктора потока не роняет программу: она либо легла, либо посчитана.
    let before = recorder.status();
    thread::spawn(|| {
        LAST_WORDS.set(Some(LastWords));
        write_step(60).unwrap();
    })
    .join()
    .unwrap();
    let after = recorder.status();
    assert_eq!(
        after.written + after.unplaced,
        before.written + before.unplaced + 2
    );

    // Поток вправе назваться и посреди работы.
    trace::event(&STEP).about(FrameId::new(1)).send().unwrap();
    trace::name_thread(&PICTURE);
    trace::event(&STEP).about(FrameId::new(2)).send().unwrap();
    let snapshot = recorder.last(Duration::from_secs(60));
    let role_of = |frame: u64| {
        let about_frame = |record: &trace::Record| record.is_about(FrameId::new(frame));
        snapshot.records().find(about_frame).unwrap().role
    };
    assert_eq!([role_of(1), role_of(2)], [None, Some(&PICTURE)]);
}
