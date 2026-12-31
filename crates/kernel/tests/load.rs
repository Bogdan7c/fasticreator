//! Нагрузка: человек, клиенты, наблюдатели, исполнители и владелец работают одновременно и мешают друг другу.
//! Порядок событий здесь случаен, поэтому сверяются не они, а то, что обязано сойтись в конце.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    allow,
    desk::{Client, Desk, clips, fade, film, package, settings},
    mirror::Mirror,
    program::{Frames, ORDER, Orders, PROBE, frame, order},
    *,
};
use kernel::*;
use protocol::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const EDITS: u64 = 200;
const JOBS: u64 = 400;
const LEASES: u64 = 300;
/// Сколько событий ждёт одного слушателя.
const WAITING: u64 = 16;

/// Как наблюдатель читает события.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// Сразу, как приходят.
    AtOnce,
    /// Сначала молчит, пока очередь не переполнится, потом читает с передышками. Ждёт он самого переполнения, а не времени:
    /// иначе на занятой машине правки успевали бы кончиться раньше, и проверять было бы нечего.
    Late,
}

struct Stage {
    desk: Desk,
    clips: Vec<String>,
    frames: Frames,
    /// Все, кто меняет что-нибудь, закончили.
    is_quiet: AtomicBool,
}

/// Упавший поток не должен оставить остальных ждать вечно: проверка обязана упасть, а не зависнуть.
struct QuietAtTheEnd<'a>(&'a Stage);

impl Drop for QuietAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.is_quiet.store(true, Ordering::Release);
    }
}

fn full_access() -> Vec<Grant> {
    vec![
        allow(Right::ReadProject),
        allow(Right::EditDirectly),
        allow(Right::ReadFrames),
        allow(Right::Export),
    ]
}

/// Правит свои и чужие клипы, часто теряет связь и тогда повторяет последнюю правку. Отвечает, сколько правок
/// принято.
fn edit_with_breaks(stage: &Stage, name: &str, seed: u64) -> u64 {
    let mut dice = Dice::new(seed);
    let mut client = stage.desk.join(name, full_access());
    let mut accepted = 0;
    for step in 0..EDITS {
        let seen = client.revision();
        let clip = dice.pick(&stage.clips).unwrap();
        // Значение своё у каждой правки: пустых не бывает.
        let value = 1.0 + (seed * EDITS + step) as f64 / 100.0;
        let edit = package(&format!("{name}-{step}"), seen, vec![fade(clip, value)]);
        let mut first = client.edit(edit.clone());
        while first.as_ref().is_err_and(Refusal::may_retry) {
            first = client.edit(edit.clone());
        }
        if dice.below(4) == 0 {
            client = client.comes_back(name);
            let again = client.edit(edit);
            match (&first, again) {
                (Ok(first), Ok(again)) => {
                    assert!(again.repeated);
                    assert_eq!(again.revision, first.revision);
                }
                (Err(first), Err(again)) => assert_eq!(&again, first),
                (first, again) => panic!("повтор ответил иначе: {first:?} и {again:?}"),
            }
        }
        match first {
            Ok(_) => accepted += 1,
            Err(refusal) => assert_eq!(refusal.code, RefusalCode::Conflict),
        }
    }
    accepted
}

/// Держит копию документа по событиям, а после разрыва перечитывает снимок. Отвечает, сколько было разрывов.
fn mirror(stage: &Stage, name: &str, reading: Reading) -> u64 {
    let client = stage.desk.join(name, vec![allow(Right::ReadProject)]);
    let mut ear = stage.desk.session.ear(client.link).unwrap();
    let mut copy = Mirror::read(&client);
    client.listen_after(&[Topic::Document], Some(copy.up_to));
    if reading == Reading::Late {
        let from = client.revision().0;
        while client.revision().0 <= from + 2 * WAITING && !stage.is_quiet.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(1));
        }
    }
    let mut gaps = 0;
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let batch = stage.desk.session.read_events(client.link, 7).unwrap();
        let is_drained = !batch.has_more;
        gaps += u64::from(batch.gap.is_some());
        if copy.follow(&client, &batch).is_err() {
            copy = Mirror::read(&client);
            client.listen_after(&[Topic::Document], Some(copy.up_to));
            continue;
        }
        if is_drained && was_quiet {
            break;
        }
        if is_drained {
            ear.wait_for_news(Duration::from_millis(5));
        }
        if reading == Reading::Late {
            thread::sleep(Duration::from_millis(60));
        }
    }
    assert_eq!(copy.objects, Mirror::read(&client).objects, "{name}");
    gaps
}

/// Одни работы считает, другие бросает, третьи останавливает по сигналу.
fn execute(stage: &Stage, seed: u64) {
    let host = &stage.desk.host;
    let mut dice = Dice::new(seed);
    let mut ear = host.ear_for_executors(&[PROBE]);
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let Some(run) = host.start_next_job(&[PROBE]) else {
            if was_quiet {
                return;
            }
            ear.wait_for_news(Duration::from_millis(5));
            continue;
        };
        for step in 0..dice.below(4) {
            if run.should_stop() {
                break;
            }
            let report = Report {
                progress: Some(f32::from(u8::try_from(step).unwrap()) / 4.0),
                memory_bytes: step,
            };
            host.report_job(&run, report);
        }
        if dice.below(10) == 0 {
            drop(run);
            continue;
        }
        let was_told_to_stop = run.should_stop();
        let current = InputVersions::from([("media".to_owned(), dice.below(2))]);
        let settled = host.finish_job(run, Outcome::Done(None), &current);
        assert!(!was_told_to_stop || settled == Settled::Stopped);
    }
}

fn order_and_cancel(stage: &Stage, name: &str, seed: u64) {
    let mut dice = Dice::new(seed);
    let client = stage.desk.join(name, full_access());
    let mut ordered: Vec<JobId> = Vec::new();
    let mut asked = 0;
    while (ordered.len() as u64) < JOBS {
        let priorities = [Priority::Idle, Priority::Background, Priority::Interactive];
        let priority = *dice.pick(&priorities).unwrap();
        let recent = &ordered[ordered.len().saturating_sub(3)..];
        let after = if dice.below(2) == 0 {
            dice.pick(recent).copied().into_iter().collect()
        } else {
            Vec::new()
        };
        asked += 1;
        let key = format!("{name}-{asked}");
        match client.act(&key, ORDER, order(priority, &after)) {
            Ok(answer) => ordered.push(serde_json::from_value(answer["job"].clone()).unwrap()),
            // Очередь полна или основа уже сорвалась: заказать ещё раз.
            Err(refusal) => assert!(matches!(
                refusal.code,
                RefusalCode::Busy | RefusalCode::Failed | RefusalCode::OutcomeUnknown
            )),
        }
        if dice.below(5) == 0
            && let Some(job) = dice.pick(&ordered)
        {
            // Работа могла закончиться раньше: тогда отказ — верный ответ.
            let _ = stage.desk.session.cancel_job(client.link, *job);
        }
    }
}

/// Берёт кадры, часть возвращает сам, часть бросает. Владелец тем временем то отзывает право, то выдаёт.
fn borrow(client: &Client, seed: u64) -> Vec<ResourceId> {
    let mut dice = Dice::new(seed);
    let mut taken = Vec::new();
    for _ in 0..LEASES {
        let keep_for = Duration::from_micros(dice.below(300));
        match client.ask(frame(8, keep_for)) {
            ServerMessage::Lease { lease, .. } => {
                taken.push(lease.id);
                if dice.below(2) == 0 {
                    client.ask(Request::Release { resource: lease.id });
                }
            }
            ServerMessage::Refused { refusal, .. } => assert!(matches!(
                refusal.code,
                RefusalCode::Busy | RefusalCode::Forbidden
            )),
            other => panic!("ждали кадра: {other:?}"),
        }
    }
    taken
}

fn change_their_mind(desk: &Desk, subject: &str) {
    for step in 0..100 {
        let grants = if step % 2 == 0 {
            Vec::new()
        } else {
            full_access()
        };
        desk.session
            .set_rights(desk.window, &connector(subject), rights(grants))
            .unwrap();
    }
}

/// Сторож: закрывает просроченное и доделывает отложенное.
fn keep(stage: &Stage) {
    let mut ear = stage.desk.host.ear_for_tick();
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let sleep = stage.desk.host.tick();
        if was_quiet {
            return;
        }
        let sleep = sleep.unwrap_or(Duration::from_millis(5));
        ear.wait_for_news(sleep.min(Duration::from_millis(5)));
    }
}

#[test]
fn everything_adds_up_after_a_storm() {
    let mut tight = settings();
    tight.hub.clients.guests = 100;
    tight.hub.events.waiting = NonZeroUsize::new(WAITING as usize).unwrap();
    tight.hub.events.kept = 10_000;
    tight.hub.jobs.finished_kept = 10_000;
    let frames = Frames::default();
    let resources = Arc::new(frames.clone());
    let desk = Desk::on(film(), tight.clone(), |ports| Ports {
        clock: Arc::new(SystemClock::started_now()),
        actions: Arc::new(Orders),
        resources,
        ..ports
    });
    let stage = Stage {
        clips: clips(&desk.document()),
        desk,
        frames,
        is_quiet: AtomicBool::new(false),
    };
    let desk = &stage.desk;
    let start = desk.revision();
    let borrower = desk.join("borrower", full_access());

    let (accepted, slow_gaps, borrowed) = thread::scope(|threads| {
        let active = QuietAtTheEnd(&stage);
        let quick = threads.spawn(|| mirror(&stage, "quick", Reading::AtOnce));
        let slow = threads.spawn(|| mirror(&stage, "slow", Reading::Late));
        let keeper = threads.spawn(|| keep(&stage));
        let executors: Vec<_> = (0..3)
            .map(|seed| {
                let stage = &stage;
                threads.spawn(move || execute(stage, seed + 100))
            })
            .collect();
        let editors = [("painter", 1), ("builder", 2), ("cutter", 3)].map(|(name, seed)| {
            let stage = &stage;
            threads.spawn(move || edit_with_breaks(stage, name, seed))
        });
        let customers = [("importer", 4), ("exporter", 5)].map(|(name, seed)| {
            let stage = &stage;
            threads.spawn(move || order_and_cancel(stage, name, seed))
        });
        let borrowing = threads.spawn(|| borrow(&borrower, 6));
        change_their_mind(desk, "borrower");
        let accepted: u64 = editors.map(|editor| editor.join().unwrap()).iter().sum();
        for customer in customers {
            customer.join().unwrap();
        }
        let borrowed = borrowing.join().unwrap();
        drop(active);
        for executor in executors {
            executor.join().unwrap();
        }
        quick.join().unwrap();
        keeper.join().unwrap();
        (accepted, slow.join().unwrap(), borrowed)
    });

    // Каждая принятая правка применена один раз, сколько бы её ни повторяли.
    assert_eq!(desk.revision().0 - start.0, accepted);
    assert!(
        slow_gaps > 0,
        "очередь ни разу не переполнилась: проверка пуста"
    );

    // Каждая работа кончилась, и рассказано об этом ровно один раз.
    let owner = desk.owner();
    let jobs = owner.situation().jobs;
    assert_eq!(jobs.len() as u64, 2 * JOBS);
    let unfinished = jobs.iter().filter(|job| !job.state.is_over());
    assert_eq!(unfinished.count(), 0);
    let mut roomy = tight;
    roomy.hub.events.waiting = NonZeroUsize::new(100_000).unwrap();
    desk.host.set_limits(roomy.hub, roomy.session);
    owner.listen_after(&[Topic::Jobs], Some(EventNumber(0)));
    let heard = owner.hear();
    assert_eq!(heard.gap, None);
    let mut endings: BTreeMap<JobId, u32> = BTreeMap::new();
    for body in bodies(&heard) {
        if let EventBody::Job { job } = body {
            *endings.entry(job.id).or_default() += 1;
        }
    }
    assert_eq!(endings.len(), jobs.len());
    assert!(endings.values().all(|times| *times == 1));

    // Каждый отданный кадр вернулся ровно один раз, даже если отдать его так и не вышло.
    desk.session.disconnect(borrower.link);
    let unique: BTreeSet<ResourceId> = borrowed.iter().copied().collect();
    assert_eq!(unique.len(), borrowed.len());
    assert!(stage.frames.given() >= borrowed.len() as u64);
    assert_eq!(stage.frames.held(), 0);
}
