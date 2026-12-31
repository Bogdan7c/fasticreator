//! Лента: помнит последнее, не склеивает звук через тишину и не мешает потоку звука, пока её читают.
#![allow(clippy::unwrap_used)]
use super::*;
use std::{sync::atomic::AtomicBool, thread};

const MONO: TapeFormat = TapeFormat {
    sample_rate: 48_000,
    channels: 1,
};
const RUN: u64 = 1;

fn tape(samples: usize) -> SoundTape {
    SoundTape::of(samples, &SnapRoom::of(1 << 30)).unwrap()
}

/// Числа подряд, начиная с этого.
fn numbers(from: usize, count: usize) -> Vec<f32> {
    (from..from + count).map(|own| own as f32).collect()
}

#[test]
fn the_tape_keeps_the_last_samples_in_order() {
    let tape = tape(3 * SHEET);
    let now = Instant::now();
    // Кусок не кратен листу: он ложится на два соседних.
    for part in 0..10 {
        let block = numbers(part * 3000, 3000);
        tape.hear(&block, RUN, MONO, now);
    }
    let heard = tape.heard();
    assert_eq!((heard.stretches.len(), heard.missed), (1, 0));
    let samples = &heard.stretches[0].samples;
    assert!(samples.len() >= 3 * SHEET, "{}", samples.len());
    let first = 30_000 - samples.len();
    assert_eq!(*samples, numbers(first, samples.len()));
    // Прочитанное с ленты не пропадает.
    assert_eq!(tape.heard(), heard);
}

/// Два канала не меняются местами, даже когда старое начало уже стёрто, а каналов нечётное число.
#[test]
fn channels_stay_in_their_places() {
    let format = TapeFormat {
        channels: 3,
        ..MONO
    };
    let tape = tape(2 * SHEET);
    for part in 0..30 {
        let block: Vec<f32> = (0..999)
            .map(|own| (part * 999 + own) as f32 % 3.0)
            .collect();
        tape.hear(&block, RUN, format, Instant::now());
    }
    let heard = tape.heard();
    let samples = &heard.stretches[0].samples;
    assert_eq!(samples[..3], [0.0, 1.0, 2.0]);
}

/// Пауза, прыжок, другая карта и долгая тишина начинают новый отрезок, а у каждого отрезка своё время.
#[test]
fn sound_across_a_silence_is_never_joined() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let slow = TapeFormat {
        sample_rate: 44_100,
        ..MONO
    };
    let tape = tape(4 * SHEET);
    tape.hear(&[1.0], RUN, MONO, at(0));
    tape.hear(&[2.0], RUN, MONO, at(10));
    // Новый пуск сразу следом.
    tape.hear(&[3.0], RUN + 1, MONO, at(20));
    // Тот же пуск, но карта успела замолчать.
    tape.hear(&[4.0], RUN + 1, MONO, at(2000));
    tape.hear(&[5.0], RUN + 1, slow, at(2010));
    let heard = tape.heard().stretches;
    let told: Vec<_> = heard
        .iter()
        .map(|own| (own.samples.as_slice(), own.until, own.format))
        .collect();
    let expected: [(&[f32], _, _); 4] = [
        (&[1.0, 2.0], at(10), MONO),
        (&[3.0], at(20), MONO),
        (&[4.0], at(2000), MONO),
        (&[5.0], at(2010), slow),
    ];
    assert_eq!(told, expected);
}

/// Читатель держит лист. Поток звука его не ждёт и ничего не теряет: пишет на следующем.
#[test]
fn a_busy_sheet_costs_the_sound_nothing() {
    let tape = tape(4 * SHEET);
    tape.hear(&[1.0], RUN, MONO, Instant::now());
    let own = tape.sheets().find(|sheet| sheet.number() == 1).unwrap();
    let reading = own.content.lock().unwrap();
    tape.hear(&[2.0], RUN, MONO, Instant::now());
    drop(reading);
    let heard = tape.heard();
    let samples: Vec<_> = heard
        .stretches
        .iter()
        .map(|own| own.samples.clone())
        .collect();
    assert_eq!((samples, heard.missed), (vec![vec![1.0, 2.0]], 0));
}

/// Занято всё: кусок пропущен, посчитан, и звук по разные стороны от него не склеен.
#[test]
fn a_block_with_nowhere_to_lie_is_counted_and_leaves_a_gap() {
    let tape = tape(1);
    tape.hear(&[1.0], RUN, MONO, Instant::now());
    let sheets = tape.sheets();
    let reading: Vec<_> = sheets.map(|own| own.content.lock().unwrap()).collect();
    tape.hear(&[2.0], RUN, MONO, Instant::now());
    drop(reading);
    tape.hear(&[3.0], RUN, MONO, Instant::now());
    let heard = tape.heard();
    assert_eq!((heard.stretches.len(), heard.missed), (2, 1));
}

/// Длинную ленту читают без остановки, а звук в неё идёт своим чередом: ни одного пропуска.
#[test]
fn a_long_reading_does_not_take_a_single_block_from_the_sound() {
    let tape = tape(500 * SHEET);
    let is_over = AtomicBool::new(false);
    let block = numbers(0, 1024);
    thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let mut times = 0;
            while !is_over.load(Ordering::Relaxed) {
                drop(tape.heard());
                times += 1;
            }
            times
        });
        for _ in 0..500 {
            tape.hear(&block, RUN, MONO, Instant::now());
            thread::sleep(Duration::from_micros(200));
        }
        is_over.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
    });
    assert_eq!(tape.heard().missed, 0);
}

#[test]
fn a_tape_takes_its_place_and_gives_it_back() {
    let room = SnapRoom::of(1 << 20);
    let tape = SoundTape::of(10 * SHEET, &room).unwrap();
    assert_eq!(room.used(), tape.bytes());
    assert_eq!(tape.bytes(), (12 * SHEET * size_of::<f32>()) as u64);
    assert!(SoundTape::of(1 << 20, &room).is_none(), "места не хватало");
    drop(tape);
    assert_eq!(room.used(), 0);
}

/// Ленту удлинили посреди отрезка, когда на ней уже стирали старое. Написанное осталось, продолжается без разрыва, а стирать начинают,
/// только когда кончатся чистые листы.
#[test]
fn a_longer_tape_remembers_what_the_short_one_heard() {
    let room = SnapRoom::of(1 << 30);
    let tape = SoundTape::of(2 * SHEET, &room).unwrap();
    let now = Instant::now();
    let hear = |parts: std::ops::Range<usize>| {
        for part in parts {
            tape.hear(&numbers(part * 1000, 1000), RUN, MONO, now);
        }
    };
    hear(0..30);
    let short = tape.heard().stretches.remove(0).samples;
    assert!(short[0] > 0.0, "старого уже нет");
    assert!(tape.grow(20 * SHEET, &room));
    hear(30..80);
    let heard = tape.heard();
    assert_eq!((heard.stretches.len(), heard.missed), (1, 0));
    let first = short[0] as usize;
    assert_eq!(heard.stretches[0].samples, numbers(first, 80_000 - first));
    hear(80..200);
    let samples = tape.heard().stretches.remove(0).samples;
    assert!(samples.len() >= 20 * SHEET, "{}", samples.len());
    let first = 200_000 - samples.len();
    assert_eq!(
        samples,
        numbers(first, samples.len()),
        "стирали самое старое"
    );
}

/// Ленту удлиняют, читают и пишут разом: ни одного пропуска. А память у неё ровно та, что нужна, и возвращается вся.
#[test]
fn a_growing_tape_does_not_take_a_single_block_from_the_sound() {
    let room = SnapRoom::of(1 << 30);
    let tape = SoundTape::of(SHEET, &room).unwrap();
    let block = numbers(0, 1024);
    thread::scope(|scope| {
        scope.spawn(|| {
            for sheets in 1..100 {
                assert!(tape.grow(sheets * SHEET, &room));
                drop(tape.heard());
            }
        });
        for _ in 0..500 {
            tape.hear(&block, RUN, MONO, Instant::now());
            thread::sleep(Duration::from_micros(100));
        }
    });
    let heard = tape.heard();
    assert_eq!((heard.stretches.len(), heard.missed), (1, 0));
    assert_eq!(tape.bytes(), SoundTape::lacking_bytes(None, 99 * SHEET));
    assert_eq!(SoundTape::lacking_bytes(Some(&tape), 99 * SHEET), 0);
    assert_eq!(room.used(), tape.bytes());
    drop(tape);
    assert_eq!(room.used(), 0);
}

#[test]
fn a_tape_with_no_place_to_grow_stays_as_it_was() {
    let room = SnapRoom::of(1 << 20);
    let tape = SoundTape::of(10 * SHEET, &room).unwrap();
    tape.hear(&[1.0], RUN, MONO, Instant::now());
    let (before, used) = (tape.heard(), room.used());
    assert!(!tape.grow(1 << 20, &room));
    assert_eq!((tape.heard(), room.used()), (before, used));
}
