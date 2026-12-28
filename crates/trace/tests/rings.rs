//! Кольца и их память: переворот, счёт вытесненного, судьба записей закончившегося потока.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    STEP, Tally, WORKER, exactly_lost, limits, open_recorder, records, step_index, write_steps,
};
use std::{thread, time::Duration};
use trace::{Label, Limits, Lost, MemoryTooSmall, NoFreeRing, Recorder, Start, Subsystem, Whose};

static SHORT_LIVED: Label = Label::thread(Subsystem::Jobs, "test.short_lived");

#[test]
fn a_full_ring_keeps_the_newest_and_counts_what_it_displaced() {
    let recorder = open_recorder(1, 8);
    let writer = recorder.writer(&WORKER).unwrap();
    let mut reader = recorder.reader(Start::Beginning);
    write_steps(&writer, 0..8);
    assert_eq!(
        recorder.status().displaced,
        0,
        "ровно полное кольцо ещё ничего не потеряло"
    );
    write_steps(&writer, 8..29);

    let batch = reader.read();
    let indices: Vec<u64> = batch.records.iter().map(step_index).collect();
    assert_eq!(indices, (21..29).collect::<Vec<_>>());
    let whose = Whose::Thread(writer.thread());
    assert_eq!(exactly_lost(&batch.losses, whose), 21);
    assert_eq!(batch.losses[0].role, Some(&WORKER));
    // Счёт самого журнала от читателей не зависит.
    assert_eq!(exactly_lost(&recorder.losses(), whose), 21);
    assert_eq!(recorder.status().displaced, 21);

    // Успевающий читатель дальше ничего не теряет, хотя кольцо продолжает оборачиваться.
    for part in 0..20 {
        write_steps(&writer, part * 5..part * 5 + 5);
        let batch = reader.read();
        assert_eq!(batch.records.len(), 5);
        assert_eq!(batch.losses, []);
    }
}

#[test]
fn records_of_a_finished_thread_wait_for_the_reader() {
    let recorder = open_recorder(4, 64);
    let finished = thread::spawn({
        let recorder = recorder.clone();
        move || {
            let writer = recorder.writer(&SHORT_LIVED).unwrap();
            write_steps(&writer, 0..10);
            writer.thread()
        }
    })
    .join()
    .unwrap();
    // Место уже занял другой поток, а прочитать прежнего ещё не успели.
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 100..110);

    let batch = recorder.reader(Start::Beginning).read();
    let of_finished = batch
        .records
        .iter()
        .filter(|record| record.thread == finished);
    let indices: Vec<u64> = of_finished
        .inspect(|record| assert_eq!(record.role, Some(&SHORT_LIVED)))
        .map(step_index)
        .collect();
    assert_eq!(indices, (0..10).collect::<Vec<_>>());
    assert_eq!(batch.losses, []);
}

#[test]
fn thousands_of_short_threads_stay_within_the_memory_limit_and_lose_only_the_oldest() {
    const THREADS: u64 = 3000;
    let limits = limits(3, 40);
    let recorder = open_recorder(3, 40);
    for number in 0..THREADS {
        let writer = recorder.writer(&SHORT_LIVED).unwrap();
        write_steps(&writer, number..number + 1);
    }
    let status = recorder.status();
    assert!(status.memory_used <= limits.memory_bytes, "{status:?}");
    assert_eq!(status.threads_writing, 0);
    assert_eq!(status.written, THREADS);

    let mut tally = Tally::default();
    let batch = recorder.reader(Start::Beginning).read();
    tally.add(&batch);
    // Три кольца по сорок хранят ровно сто двадцать последних потоков, а не три.
    let indices: Vec<u64> = batch.records.iter().map(step_index).collect();
    assert_eq!(indices, (THREADS - 120..THREADS).collect::<Vec<_>>());
    let lost = tally.lost.values().sum::<u64>() + tally.forgotten;
    assert_eq!(lost, THREADS - 120);
    assert!(
        tally.forgotten > 0,
        "имена давно ушедших дорожка не помнит и не выдумывает"
    );
}

#[test]
fn losses_are_named_after_the_thread_that_wrote_them() {
    let recorder = open_recorder(1, 10);
    let mut reader = recorder.reader(Start::Beginning);
    let write = |role, count| {
        let writer = recorder.writer(role).unwrap();
        write_steps(&writer, 0..count);
        Whose::Thread(writer.thread())
    };
    let first = write(&SHORT_LIVED, 7);
    let second = write(&WORKER, 6);
    let third = write(&SHORT_LIVED, 5);
    let batch = reader.read();
    assert_eq!(batch.records.len(), 10);
    // Из восемнадцати вытеснены восемь первых: все семь первого и одна второго.
    assert_eq!(exactly_lost(&batch.losses, first), 7);
    assert_eq!(exactly_lost(&batch.losses, second), 1);
    assert_eq!(exactly_lost(&batch.losses, third), 0);
}

#[test]
fn a_thread_without_a_ring_is_refused_and_gets_one_when_it_is_freed() {
    let recorder = open_recorder(1, 16);
    let writer = recorder.writer(&WORKER).unwrap();
    assert_eq!(
        recorder.writer(&WORKER).err(),
        Some(NoFreeRing { threads: 1 })
    );
    drop(writer);
    let writer = recorder.writer(&WORKER).unwrap();
    assert!(writer.event(&STEP).send().is_some());
}

#[test]
fn the_limit_comes_from_the_owner() {
    let one_ring = Limits::memory_for(1, records(100));
    let too_small = Limits {
        memory_bytes: one_ring - 1,
        records_per_thread: records(100),
    };
    assert_eq!(
        Recorder::new(too_small).err(),
        Some(MemoryTooSmall {
            given_bytes: one_ring - 1,
            needed_bytes: one_ring,
        })
    );
    // Число пишущих следует за памятью, а при той же памяти — за глубиной кольца.
    let threads = |memory_bytes, depth| {
        let limits = Limits {
            memory_bytes,
            records_per_thread: records(depth),
        };
        Recorder::new(limits).unwrap().status().threads_limit
    };
    let ten_rings = Limits::memory_for(10, records(4096));
    assert_eq!(threads(ten_rings, 4096), 10);
    assert_eq!(threads(ten_rings * 2, 4096), 20);
    assert_eq!(threads(ten_rings, 8192), 5);

    // До первой записи под кольца не взято почти ничего, а полный журнал не выходит за предел.
    let limits = limits(8, 1000);
    let recorder = open_recorder(8, 1000);
    assert!(recorder.status().memory_used < limits.memory_bytes / 100);
    let writers: Vec<_> = (0..8).map(|_| recorder.writer(&WORKER).unwrap()).collect();
    let status = recorder.status();
    assert_eq!(status.threads_writing, writers.len());
    assert!(status.memory_used <= limits.memory_bytes);
    assert!(status.memory_used > limits.memory_bytes * 9 / 10);
}

#[test]
fn a_reader_that_comes_late_says_how_much_it_cannot_judge() {
    let recorder = open_recorder(1, 10);
    let writer = recorder.writer(&WORKER).unwrap();
    // Часы Windows шагают по 100 нс: без паузы приход потока и `start` совпали бы, и журнал знал бы потерю точно.
    thread::sleep(Duration::from_millis(5));
    let start = recorder.now();
    write_steps(&writer, 0..25);
    let batch = recorder.reader(Start::Since(start)).read();
    assert_eq!(batch.records.len(), 10);
    let [loss] = batch.losses[..] else {
        panic!("одна потеря: {:?}", batch.losses);
    };
    assert_eq!(loss.whose, Whose::Thread(writer.thread()));
    assert_eq!(loss.records, Lost::AtMost(15));
}
