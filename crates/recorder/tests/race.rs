//! Гонка триггера и вытеснения: закреплённый фрагмент либо цел, либо честно говорит, чего в нём нет.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{PATIENCE, WORKER, index_of, quiet, stand};
use recorder::{LostBy, LostRecords, TriggerKind};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use trace::Window;

struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn a_fragment_pinned_under_fire_never_hides_a_hole() {
    let mut settings = quiet();
    // Кольцо оборачивается быстрее, чем рекордер успевает моргнуть.
    settings.memory.records_per_thread = 256;
    settings.pace.collect_every = Duration::from_millis(5);
    settings.triggers.most_fragments = 100;
    settings.memory.fragment_bytes = 256 << 10;
    settings.memory.pinned_bytes = 64 << 20;
    let stand = stand(settings);
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                let writer = stand.journal.writer(&WORKER).unwrap();
                let mut step = 0;
                while !is_over.load(Ordering::Relaxed) {
                    common::write_steps(&writer, step..step + 1);
                    step += 1;
                }
            });
        }
        // Упавшая проверка тоже обязана отпустить пишущих, иначе она повиснет вместо ответа.
        let _over = Over(&is_over);
        common::wait_until("все трое пишут", || {
            let status = stand.journal.status();
            status.threads_writing == 3 && status.displaced > 10_000
        });
        let mut seen = 0;
        for _ in 0..40 {
            let window = Window {
                before: Duration::from_micros(30),
                after: Duration::from_micros(200),
            };
            let id = stand.flight.pin(window).unwrap();
            common::wait_until("фрагмент собран", || {
                stand.flight.collect_now();
                stand.flight.fragment(id).is_ok()
            });
            let story = stand.flight.fragment(id).unwrap();
            let mut last = BTreeMap::new();
            let mut holes = BTreeMap::<u32, u64>::new();
            for entry in story.entries() {
                let step = index_of(entry);
                if let Some(previous) = last.insert(entry.thread, step) {
                    assert!(step > previous);
                    *holes.entry(entry.thread).or_default() += step - previous - 1;
                }
            }
            for (thread, missing) in holes {
                let losses = story.losses().iter();
                let of_thread = losses.filter(|loss| loss.by == LostBy::Thread(thread));
                let told: u64 = of_thread
                    .map(|loss| match loss.records {
                        LostRecords::Exactly(records) | LostRecords::AtMost(records) => records,
                        LostRecords::Unknown => u64::MAX,
                    })
                    .sum();
                assert!(
                    missing <= told,
                    "поток {thread}: дыра {missing}, сказано {told}"
                );
            }
            let entries = story.entries().len();
            seen += entries;
            // Дальше кольца оборачиваются сколько угодно раз: закреплённое не меняется.
            std::thread::sleep(Duration::from_millis(1));
            let later = stand.flight.fragment(id).unwrap();
            assert_eq!(later.entries().len(), entries);
            stand.flight.release(id);
        }
        // Один фрагмент длится доли миллисекунды и бывает пустым: пишущих мог остановить планировщик.
        assert!(seen > 0, "проверка видела настоящие записи");
    });
}

/// Просьба из потока картинки не ждёт и не теряется, даже когда просят все сразу.
#[test]
fn requests_from_many_threads_are_merged_but_never_lost() {
    let stand = stand(quiet());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..1000 {
                    stand.flight.trigger(TriggerKind::Error);
                }
            });
        }
    });
    stand.flight.collect_now();
    let status = stand.flight.status();
    assert_eq!(status.fragments.len(), 1);
    let served = status.fragments[0].repeats + 1;
    assert_eq!(served + status.merged_requests, 8000);
}

/// Прошлое забрано к возврату из просьбы: следующий же оборот кольца ему не страшен.
#[test]
fn what_was_there_at_the_moment_of_pinning_stays() {
    let mut settings = quiet();
    settings.memory.records_per_thread = 64;
    let stand = stand(settings);
    let writer = stand.writer();
    common::write_steps(&writer, 0..50);
    let window = Window {
        before: PATIENCE,
        after: Duration::ZERO,
    };
    let id = stand.flight.pin(window).unwrap();
    common::write_steps(&writer, 50..1000);
    stand.flight.collect_now();
    let story = stand.flight.fragment(id).unwrap();
    assert_eq!(common::steps(&story), (0..50).collect::<Vec<_>>());
    assert!(story.losses().is_empty(), "{:?}", story.losses());
}

/// Срок между проходами назначен для тихой жизни. В бурю рекордер заглядывает чаще сам, и диск получает
/// почти всё, а недополученное посчитано.
#[test]
fn a_storm_makes_the_recorder_look_more_often() {
    const RING: u32 = 1024;
    const REST: Duration = Duration::from_millis(100);
    let mut settings = common::on_disk();
    settings.memory.records_per_thread = RING;
    settings.pace.collect_every = REST;
    settings.disk.flush_every = Duration::from_millis(50);
    let stand = stand(settings);
    let writer = stand.writer();
    const STORM: u64 = 30_000;
    // За назначенный срок кольцо обернулось бы десять раз.
    const RECORDS_A_SECOND: f64 = 100_000.0;
    let began = Instant::now();
    let (mut told, mut last) = (0, began);
    while told < STORM {
        std::thread::sleep(Duration::from_millis(1));
        // Пауза в миллисекунду на иной машине длится восемь, и буря по счёту пауз вышла бы тихой. Поэтому записей
        // столько, сколько прошло времени, но не больше половины кольца: залпа длиннее не спас бы никто.
        let passed = last.elapsed().as_secs_f64();
        last = Instant::now();
        let due = (passed * RECORDS_A_SECOND) as u64;
        let portion = due.clamp(1, u64::from(RING / 2)).min(STORM - told);
        common::write_steps(&writer, told..told + portion);
        told += portion;
    }
    let lasted = began.elapsed();
    stand.flight.flush(PATIENCE);
    let status = stand.flight.status().disk;
    let written = common::steps(&stand.read_disk().0).len() as u64;
    assert_eq!(written, status.written_records);
    assert_eq!(written + status.displaced_records, STORM);
    // С постоянным сроком за каждый заход дошло бы не больше одного кольца, и ещё одно — в конце: больше бывает, только
    // если заглядывать чаще. Насколько чаще, решает машина: на иной и миллисекунда сна длится восемь.
    let visits = lasted.as_secs_f64() / REST.as_secs_f64() + 1.0;
    let at_steady_pace = visits * f64::from(RING);
    assert!(
        written as f64 > at_steady_pace,
        "дошло {written}, а без спешки дошло бы {at_steady_pace:.0}"
    );
}
