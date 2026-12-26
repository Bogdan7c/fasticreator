//! Много пишущих и читателей сразу: записи приходят целыми, а прочитанное и потерянное сходится до единицы.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Tally, WORKER, open_recorder, step_index, write_steps};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    thread,
};
use trace::{
    FrameId, Id, Interval, JobId, Label, Level, LossReason, Lost, Number, OperationId, PlanId,
    Record, RevisionId, Start, SubmissionId, Subsystem, ThreadNumber, Unit, Value, Whose, Writer,
};

static FULL: Label = Label::new(Subsystem::Jobs, Level::Trace, "test.full");

/// Число, по которому видно и пишущего, и номер записи, и место в ней: соседние не похожи.
fn fingerprint(writer: u64, index: u64, place: u64) -> u64 {
    let seed = (writer << 40) ^ (index << 4) ^ place;
    seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 1
}

/// Запись, занятая целиком: смесь двух таких себя выдаст.
fn write_full(writer: &Writer, name: u64, index: u64) {
    let print = |place| fingerprint(name, index, place);
    writer
        .event(&FULL)
        .about(FrameId::new(name))
        .about(JobId::new(index))
        .about(OperationId::new(print(0)))
        .caused_by(RevisionId::new(print(1)))
        .caused_by(PlanId::new(print(2)))
        .caused_by(SubmissionId::new(print(3)))
        .value(Value::count(print(4)))
        .value(Value::new(Number::Real(index as f64), Unit::Ratio))
        .value(Value::bytes(print(5)))
        .value(Value::ticks(print(6) as i64))
        .send()
        .unwrap();
}

/// Сверяет запись с тем, что пишущий обязан был положить, и возвращает её номер у пишущего.
fn check_whole(record: &Record) -> (u64, u64) {
    let subjects: Vec<Id> = record.subjects().collect();
    let [Id::Frame(name), Id::Job(index), operation] = subjects[..] else {
        panic!("предметы перемешаны: {record:?}");
    };
    let (name, index) = (name.number(), index.number());
    let print = |place| fingerprint(name, index, place);
    assert_eq!(operation, OperationId::new(print(0)).into(), "{record:?}");
    let causes: Vec<Id> = record.causes().collect();
    let expected = [
        RevisionId::new(print(1)).into(),
        PlanId::new(print(2)).into(),
        SubmissionId::new(print(3)).into(),
    ];
    assert_eq!(causes, expected, "{record:?}");
    let values: Vec<Value> = record.values().collect();
    let expected = [
        Value::count(print(4)),
        Value::ratio(index as f64),
        Value::bytes(print(5)),
        Value::ticks(print(6) as i64),
    ];
    assert_eq!(values, expected, "{record:?}");
    assert!(!record.is_truncated);
    (name, index)
}

#[test]
fn writers_and_readers_together_never_see_a_torn_record_and_count_every_loss() {
    const WRITERS: u64 = 6;
    const READERS: usize = 3;
    const RECORDS: u64 = 200_000;
    // Кольцо намного короче работы: пишущие всё время затирают то, что читают в этот миг.
    let recorder = open_recorder(WRITERS as usize, 48);
    let still_writing = AtomicUsize::new(WRITERS as usize);
    thread::scope(|scope| {
        let readers: Vec<_> = (0..READERS)
            .map(|_| {
                scope.spawn(|| {
                    let mut reader = recorder.reader(Start::Beginning);
                    let mut tally = Tally::default();
                    let mut last_index: HashMap<ThreadNumber, u64> = HashMap::new();
                    loop {
                        // Сначала «все закончили», потом чтение: иначе последние записи прошли бы мимо.
                        let is_last_read = still_writing.load(Ordering::Acquire) == 0;
                        let batch = reader.read();
                        for record in &batch.records {
                            let (_, index) = check_whole(record);
                            let previous = last_index.insert(record.thread, index);
                            assert!(
                                previous < Some(index),
                                "порядок потока: {previous:?}, {index}"
                            );
                        }
                        tally.add(&batch);
                        if is_last_read {
                            break tally;
                        }
                    }
                })
            })
            .collect();
        let writers: Vec<_> = (0..WRITERS)
            .map(|name| {
                let (recorder, still_writing) = (&recorder, &still_writing);
                scope.spawn(move || {
                    let writer = recorder.writer(&WORKER).unwrap();
                    for index in 0..RECORDS {
                        write_full(&writer, name, index);
                    }
                    still_writing.fetch_sub(1, Ordering::Release);
                    writer.thread()
                })
            })
            .collect();
        let threads: Vec<ThreadNumber> = writers
            .into_iter()
            .map(|writer| writer.join().unwrap())
            .collect();
        for reader in readers {
            let tally = reader.join().unwrap();
            for thread in &threads {
                assert_eq!(
                    tally.of(*thread),
                    RECORDS,
                    "прочитано и потеряно вместе, {thread}"
                );
            }
            assert_eq!(tally.forgotten, 0);
            assert!(
                tally.read.values().sum::<u64>() > 0,
                "читатель не увидел ничего"
            );
            assert!(
                tally.lost.values().sum::<u64>() > 0,
                "кольцо ни разу не обернулось под чтением"
            );
        }
    });
    assert_eq!(recorder.status().written, WRITERS * RECORDS);
}

#[test]
fn readers_do_not_take_records_from_each_other() {
    let recorder = open_recorder(1, 100);
    let writer = recorder.writer(&WORKER).unwrap();
    let mut patient = recorder.reader(Start::Beginning);
    let mut eager = recorder.reader(Start::Beginning);
    let mut seen_by_eager = Vec::new();
    for part in 0..4 {
        write_steps(&writer, part * 10..part * 10 + 10);
        seen_by_eager.extend(eager.read().records.iter().map(step_index));
    }
    let seen_by_patient: Vec<u64> = patient.read().records.iter().map(step_index).collect();
    assert_eq!(seen_by_eager, (0..40).collect::<Vec<_>>());
    assert_eq!(seen_by_patient, seen_by_eager);
    assert!(
        patient.read().records.is_empty(),
        "второй раз то же не приходит"
    );
    // Кто пришёл позже, начинает со своего места и чужих не сдвигает.
    let mut latecomer = recorder.reader(Start::Now);
    write_steps(&writer, 40..41);
    for reader in [&mut patient, &mut eager, &mut latecomer] {
        assert_eq!(
            reader
                .read()
                .records
                .iter()
                .map(step_index)
                .collect::<Vec<_>>(),
            [40]
        );
    }
}

#[test]
fn a_snapshot_names_every_thread_whose_record_it_missed() {
    const SNAPSHOTS: u64 = 150;
    const RECORDS_PER_SNAPSHOT: u64 = 30;
    // Потоков намного больше, чем ядер: их то и дело останавливают посреди записи.
    let writers = 4 * thread::available_parallelism().unwrap().get();
    let recorder = open_recorder(writers, (SNAPSHOTS * RECORDS_PER_SNAPSHOT) as usize);
    let mut snapshots = Vec::new();
    // Пишущие не убегают вперёд: каждому снимку достаётся своя работа, а кольца вмещают её всю.
    let allowed = AtomicU64::new(0);
    thread::scope(|scope| {
        for _ in 0..writers {
            scope.spawn(|| {
                let writer = recorder.writer(&WORKER).unwrap();
                for index in 0..SNAPSHOTS * RECORDS_PER_SNAPSHOT {
                    while index >= allowed.load(Ordering::Acquire) {
                        thread::yield_now();
                    }
                    write_steps(&writer, index..index + 1);
                }
            });
        }
        let mut from = recorder.now();
        for _ in 0..SNAPSHOTS {
            let written = recorder.status().written;
            allowed.fetch_add(RECORDS_PER_SNAPSHOT, Ordering::Release);
            while recorder.status().written < written + writers as u64 {
                thread::yield_now();
            }
            let to = recorder.now();
            let focus = to;
            snapshots.push(recorder.snapshot(Interval { from, to, focus }));
            from = to;
        }
    });
    let all = recorder.reader(Start::Beginning).read();
    assert_eq!(all.losses, [], "кольца вмещают всё, сверять есть с чем");
    let mut checked = 0;
    let mut complete = 0;
    for snapshot in &snapshots {
        assert!(snapshot.is_finished());
        let begin = all
            .records
            .partition_point(|record| record.written < snapshot.interval.from);
        let mut absent: HashMap<Whose, u64> = HashMap::new();
        let mut given = snapshot.records().map(|record| record.id).peekable();
        let inside = |record: &&Record| record.written <= snapshot.interval.to;
        for record in all.records[begin..].iter().take_while(inside) {
            checked += 1;
            if given.next_if_eq(&record.id).is_none() {
                *absent.entry(Whose::Thread(record.thread)).or_default() += 1;
            }
        }
        assert_eq!(given.next(), None, "лишнего снимок не отдаёт");
        // Чего нет, то названо: у застигнутого потока не хватает самое большее одной записи.
        for (whose, records) in &absent {
            let named = snapshot.losses.iter().find(|loss| loss.whose == *whose);
            let loss = named.unwrap_or_else(|| panic!("{records} пропали молча"));
            assert_eq!(
                (loss.reason, loss.records),
                (LossReason::BeingWritten, Lost::AtMost(1))
            );
            assert_eq!(*records, 1);
        }
        complete += usize::from(snapshot.is_complete());
    }
    assert!(checked >= SNAPSHOTS * writers as u64, "{checked}");
    println!("полных снимков {complete} из {SNAPSHOTS}, записей в них {checked}");
}

#[test]
fn records_taken_one_by_one_are_the_same_as_in_a_batch() {
    let recorder = open_recorder(2, 16);
    let writers = [0, 1].map(|_| recorder.writer(&WORKER).unwrap());
    let mut by_batch = recorder.reader(Start::Beginning);
    let mut one_by_one = recorder.reader(Start::Beginning);
    for part in 0..3 {
        for writer in &writers {
            write_steps(writer, part * 40..part * 40 + 40);
        }
        let batch = by_batch.read();
        let mut taken = Vec::new();
        let losses = one_by_one.read_each(|record| taken.push(record));
        assert_eq!(losses, batch.losses);
        taken.sort_by_key(|record| (record.written, record.id));
        let ids = |records: &[Record]| records.iter().map(|record| record.id).collect::<Vec<_>>();
        assert_eq!(ids(&taken), ids(&batch.records));
        assert_eq!(taken.len(), 32);
    }
}
