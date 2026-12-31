//! Читатель спит, пока в журнал не пишут, и ни одной записи не просыпает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, open_recorder, write_steps};
use std::{
    sync::mpsc::channel,
    thread,
    time::{Duration, Instant},
};
use trace::{Reader, Start};

/// Дольше сна не бывает: проспавший покажет себя ожиданием, а не зависанием.
const FOREVER: Duration = Duration::from_secs(20);

/// Спит до новостей и отвечает, долго ли.
fn sleep(reader: &Reader, at_most: Duration) -> Duration {
    let began = Instant::now();
    if let Some(nap) = reader.nap() {
        nap.sleep(Some(at_most));
    }
    began.elapsed()
}

#[test]
fn silence_wakes_nobody() {
    let recorder = open_recorder(2, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    write_steps(&writer, 0..10);
    let mut reader = recorder.reader(Start::Beginning);
    assert!(reader.nap().is_none(), "прочесть уже есть что");
    assert_eq!(reader.read().records.len(), 10);
    let short = Duration::from_millis(50);
    assert!(
        sleep(&reader, short) >= short,
        "никто не писал, а он проснулся"
    );
    // Проспал и ушёл: о нём не помнят, и чужая запись его уже не будит.
    write_steps(&writer, 10..11);
    assert_eq!(reader.read().records.len(), 1);
    assert!(
        sleep(&reader, short) >= short,
        "звонок остался от прошлого сна"
    );
}

#[test]
fn the_first_record_wakes_every_sleeper() {
    const SLEEPERS: usize = 3;
    let recorder = open_recorder(2, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let (asleep, is_asleep) = channel();
    thread::scope(|scope| {
        let sleepers: Vec<_> = (0..SLEEPERS)
            .map(|_| {
                let (mut reader, asleep) = (recorder.reader(Start::Now), asleep.clone());
                scope.spawn(move || {
                    let nap = reader.nap().expect("журнал пуст");
                    asleep.send(()).unwrap();
                    nap.sleep(None);
                    reader.read().records.len()
                })
            })
            .collect();
        (0..SLEEPERS).for_each(|_| is_asleep.recv().unwrap());
        write_steps(&writer, 0..1);
        for sleeper in sleepers {
            assert_eq!(sleeper.join().unwrap(), 1);
        }
    });
}

/// Поток без кольца теряет записи, и об этом читателю тоже пора узнать.
#[test]
fn a_loss_without_a_ring_wakes_too() {
    let recorder = open_recorder(1, 64);
    trace::install(recorder.clone()).unwrap();
    let _taken = recorder.writer(&WORKER).unwrap();
    let mut reader = recorder.reader(Start::Now);
    thread::scope(|scope| {
        let (asleep, is_asleep) = channel();
        let sleeper = scope.spawn(move || {
            let nap = reader.nap().expect("журнал пуст");
            asleep.send(()).unwrap();
            nap.sleep(None);
            reader.read().losses.len()
        });
        is_asleep.recv().unwrap();
        assert!(trace::event(&common::STEP).send().is_none());
        assert_eq!(sleeper.join().unwrap(), 1);
    });
}

/// Пишут вразнобой и с паузами, а читатели спят только без срока «на всякий случай»: проспанная запись задержала бы проверку на [`FOREVER`].
#[test]
fn no_record_is_slept_through() {
    const WRITERS: u64 = 3;
    const RECORDS: u64 = 4_000;
    let recorder = open_recorder(WRITERS as usize, 8_192);
    thread::scope(|scope| {
        let readers: Vec<_> = (0..2)
            .map(|_| {
                let mut reader = recorder.reader(Start::Beginning);
                scope.spawn(move || {
                    let (mut read, mut longest) = (0, Duration::ZERO);
                    while read < WRITERS * RECORDS {
                        longest = longest.max(sleep(&reader, FOREVER));
                        read += reader.read().records.len() as u64;
                    }
                    longest
                })
            })
            .collect();
        for name in 0..WRITERS {
            let writer = recorder.writer(&WORKER).unwrap();
            scope.spawn(move || {
                for index in 0..RECORDS {
                    write_steps(&writer, index..index + 1);
                    // Паузы разной длины: читатель успевает и заснуть, и только начать засыпать.
                    match (index * 7 + name) % 11 {
                        0 => thread::sleep(Duration::from_micros(30)),
                        1..=3 => thread::yield_now(),
                        _ => {}
                    }
                }
            });
        }
        for reader in readers {
            let longest = reader.join().unwrap();
            assert!(longest < FOREVER / 2, "запись проспали: {longest:?}");
        }
    });
}
