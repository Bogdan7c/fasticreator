//! Потоки, которым не досталось кольца: записать им некуда, но каждая потеря названа по имени и по времени.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{STEP, WORKER, open_recorder};
use std::{
    collections::BTreeMap,
    thread::{self, sleep},
    time::Duration,
};
use trace::{JobId, Label, Loss, LossReason, Lost, Phase, Record, Start, Subsystem, Whose};

static PICTURE: Label = Label::thread(Subsystem::Playback, "ringless.picture");
static DECODER: Label = Label::thread(Subsystem::Decoding, "ringless.decoder");

/// Поток с такой ролью делает работу и заканчивается.
fn in_thread_named(role: &'static Label, work: impl FnOnce() + Send + 'static) {
    let named = move || {
        trace::name_thread(role);
        work();
    };
    thread::spawn(named).join().unwrap();
}

/// Потери по ролям: у каждого потока здесь она своя.
fn by_role(losses: &[Loss]) -> BTreeMap<&'static str, Lost> {
    let named = losses.iter().map(|loss| {
        assert_eq!(loss.reason, LossReason::NoRing);
        assert!(matches!(loss.whose, Whose::Thread(_)), "{loss:?}");
        (loss.role.unwrap().name(), loss.records)
    });
    named.collect()
}

/// Общий журнал один на процесс, поэтому вся его жизнь — в одной проверке.
#[test]
fn a_thread_without_a_ring_is_named_and_does_not_spoil_later_snapshots() {
    trace::install(open_recorder(1, 64)).unwrap();
    let recorder = trace::installed().unwrap();
    let holder = recorder.writer(&WORKER).unwrap();
    let mut reader = recorder.reader(Start::Beginning);

    // Отрезок — это две записи, и потеряны обе.
    in_thread_named(&PICTURE, || {
        trace::event(&STEP).about(JobId::new(1)).start().end();
    });
    let between = recorder.now();
    in_thread_named(&DECODER, || {
        for _ in 0..3 {
            trace::event(&STEP).send();
        }
    });
    assert_eq!(recorder.status().unplaced, 5);
    let both = [
        (DECODER.name(), Lost::Exactly(3)),
        (PICTURE.name(), Lost::Exactly(2)),
    ];
    assert_eq!(by_role(&reader.read().losses), both.into());
    assert_eq!(reader.read().losses, [], "второй раз о том же не говорят");
    assert_eq!(by_role(&recorder.losses()), both.into());
    let minute = Duration::from_secs(60);
    assert_eq!(by_role(&recorder.last(minute).losses), both.into());

    // Время потерь известно: окно, начатое между двумя потоками, винит только второй.
    let since = recorder.now().since(between).unwrap();
    assert_eq!(
        by_role(&recorder.last(since).losses),
        [(DECODER.name(), Lost::Exactly(3))].into()
    );
    // А снимок более поздних мгновений вправе сказать «потерь нет».
    sleep(Duration::from_millis(60));
    let later = recorder.last(Duration::from_millis(20));
    assert!(later.is_finished());
    assert_eq!(later.losses, []);

    // Окно задело только часть потерь потока: какую, уже не узнать.
    let (middle, when_middle) = std::sync::mpsc::channel();
    in_thread_named(&PICTURE, move || {
        trace::event(&STEP).send();
        sleep(Duration::from_millis(5));
        middle.send(recorder.now()).unwrap();
        sleep(Duration::from_millis(5));
        trace::event(&STEP).send();
    });
    let since = recorder.now().since(when_middle.recv().unwrap()).unwrap();
    assert_eq!(
        by_role(&recorder.last(since).losses),
        [(PICTURE.name(), Lost::AtMost(2))].into()
    );

    // Кольцо освободилось посреди отрезка: конец записан и признаётся, что начала в журнале нет.
    reader.read();
    let freed = thread::spawn(move || {
        let span = trace::event(&STEP).about(JobId::new(7)).start();
        assert_eq!(span.id(), None);
        drop(holder);
        span.end();
    });
    freed.join().unwrap();
    let batch = reader.read();
    let [end] = batch.records[..] else {
        panic!("один конец: {:?}", batch.records);
    };
    assert_eq!((end.phase, end.opening()), (Phase::End, None));
    assert!(end.is_about(JobId::new(7)));
    assert_eq!(batch.losses.len(), 1);
    assert_eq!(batch.losses[0].records, Lost::Exactly(1), "потеряно начало");
    assert_eq!(batch.losses[0].whose, Whose::Thread(end.thread));

    // Имён хватает не на всех, но считают всех.
    let _holder = recorder.writer(&WORKER).unwrap();
    let mut crowd = recorder.reader(Start::Now);
    for _ in 0..100 {
        thread::spawn(|| trace::event(&STEP).send()).join().unwrap();
    }
    let losses = crowd.read().losses;
    let lost_by = |is_wanted: fn(&Whose) -> bool| -> u64 {
        let wanted = losses.iter().filter(|loss| is_wanted(&loss.whose));
        wanted
            .map(|loss| match loss.records {
                Lost::Exactly(records) => records,
                Lost::AtMost(_) => panic!("читатель был на месте: {loss:?}"),
            })
            .sum()
    };
    let named = lost_by(|whose| matches!(whose, Whose::Thread(_)));
    let forgotten = lost_by(|whose| matches!(whose, Whose::Forgotten));
    assert_eq!(named + forgotten, 100);
    assert!(named > 0 && forgotten > 0, "{named} и {forgotten}");
    let records: Vec<Record> = recorder.reader(Start::Beginning).read().records;
    assert_eq!(records.len(), 1, "записей без кольца не появилось");
}
