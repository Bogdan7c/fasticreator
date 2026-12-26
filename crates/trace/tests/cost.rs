//! Цена записи. Пределов не утверждает: числа зависят от машины и её загрузки, их читает человек.
//!
//! `cargo test --release -p trace --test cost -- --ignored --nocapture`
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{STEP, WORKER, open_recorder};
use std::{
    hint::black_box,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use trace::{FrameId, JobId, Level, PlanId, Reader, Recorder, Start, Subsystem, Value};

/// Прогоны короткие и частые: на загруженной машине часть из них успевает пройти без помех.
const RECORDS: u64 = 20_000;
const RUNS: usize = 1000;

fn measure(name: &str, mut one: impl FnMut(u64)) {
    let mut runs: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            (0..RECORDS).for_each(&mut one);
            start.elapsed().as_nanos() as f64 / RECORDS as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    println!(
        "{name:<52} {:>7.2} нс, лучший {:>6.2}",
        runs[RUNS / 2],
        runs[0]
    );
}

fn small(number: u64) {
    black_box(trace::event(&STEP).about(FrameId::new(number)).send());
}

fn full(number: u64) {
    let sent = trace::event(&STEP)
        .about(FrameId::new(number))
        .about(JobId::new(number))
        .caused_by(PlanId::new(number))
        .value(Value::count(number))
        .value(Value::bytes(number))
        .send();
    black_box(sent);
}

fn read_until(stop: &AtomicBool, mut reader: Reader) -> usize {
    let mut read = 0;
    while !stop.load(Ordering::Relaxed) {
        read += reader.read().records.len();
        thread::sleep(Duration::from_millis(5));
    }
    read
}

#[test]
#[ignore = "замер, а не проверка"]
fn cost_of_one_record() {
    measure("пустой цикл", |number| {
        black_box(number);
    });
    measure("один взгляд на часы", |_| {
        black_box(Instant::now());
    });
    measure("журнала нет", small);
    trace::install(open_recorder(16, 4096)).unwrap();
    let recorder: &Recorder = trace::installed().unwrap();
    recorder.set_level(Subsystem::Jobs, Level::Off);
    measure("выключено: событие", small);
    measure("выключено: пять полей", full);
    recorder.set_level(Subsystem::Jobs, Level::Events);
    measure("включено: событие", small);
    measure("включено: пять полей", full);
    measure(
        "включено: отрезок (две записи)",
        |number| {
            black_box(trace::event(&STEP).about(JobId::new(number)).start()).end();
        },
    );
    let writer = recorder.writer(&WORKER).unwrap();
    measure(
        "заранее занятое кольцо: событие",
        |number| {
            black_box(writer.event(&STEP).about(FrameId::new(number)).send());
        },
    );
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let readers =
            [0, 1].map(|_| scope.spawn(|| read_until(&stop, recorder.reader(Start::Now))));
        measure("включено, рядом два читателя: пять полей", full);
        stop.store(true, Ordering::Relaxed);
        let read = readers.map(|reader| reader.join().unwrap());
        println!("  читатели забрали {read:?}");
    });
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        for _ in 0..7 {
            scope.spawn(|| {
                let mut number = 0;
                while !stop.load(Ordering::Relaxed) {
                    full(number);
                    number += 1;
                }
            });
        }
        measure("включено, рядом семь пишущих: пять полей", full);
        stop.store(true, Ordering::Relaxed);
    });
    let whole = trace::Interval {
        from: recorder.now() - Duration::from_secs(600),
        to: recorder.now(),
        focus: recorder.now(),
    };
    let records = recorder.snapshot(whole).records().count();
    let best = |work: &dyn Fn()| {
        let runs = (0..20).map(|_| {
            let start = Instant::now();
            work();
            start.elapsed()
        });
        runs.min().unwrap()
    };
    println!(
        "снимок всех колец, {records} записей: {:?}",
        best(&|| drop(recorder.snapshot(whole)))
    );
    let snapshot = recorder.snapshot(whole);
    println!(
        "разбор всех его записей: {:?}",
        best(&|| snapshot.records().for_each(|record| {
            black_box(record);
        }))
    );
    println!(
        "граф причин по нему: {:?}",
        best(&|| drop(snapshot.causes()))
    );
}
