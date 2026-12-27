//! Нагрузка: человек, клиенты, наблюдатели, исполнители и владелец работают одновременно и мешают друг другу.
//! Порядок событий здесь случаен, поэтому сверяются не они, а то, что обязано сойтись в конце.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    session::{Mirror, Session, Set},
    *,
};
use kernel::*;
use protocol::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroUsize,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const EDITS: u64 = 200;
const JOBS: u64 = 400;
const LEASES: u64 = 300;
const PROBE: &str = "media.probe";

struct Stage {
    session: Session,
    clock: SystemClock,
    /// Все, кто меняет что-нибудь, закончили.
    is_quiet: AtomicBool,
    returned: Mutex<Vec<ResourceId>>,
}

impl Stage {
    fn now(&self) -> Now {
        self.clock.now()
    }

    fn join(&self, name: &str, grants: Vec<Grant>) -> Link {
        join_guest(&mut self.session.lock().hub, name, grants, self.now())
    }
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

/// Правит свои и чужие числа, часто теряет связь и тогда повторяет последнюю правку. Отвечает, сколько правок
/// принято.
fn edit_with_breaks(stage: &Stage, name: &str, seed: u64) -> u64 {
    let mut dice = Dice::new(seed);
    let mut link = stage.join(name, full_access());
    let mut accepted = 0;
    for step in 0..EDITS {
        let expected = stage.session.lock().document.revision;
        let set = Set {
            key: format!("{name}-{step}"),
            object: dice.below(12),
            value: i64::try_from(dice.below(1000)).unwrap(),
            expected,
        };
        let first = stage.session.edit(link, &set, stage.now());
        if dice.below(4) == 0 {
            let mut inside = stage.session.lock();
            inside.hub.disconnect(link, stage.now());
            let arrival = arrival(name, guest(name));
            let id = inside.hub.session().clone();
            let back = comes_back(arrival, &id, link.client());
            let back = inside.hub.connect(back, stage.now()).unwrap();
            assert_eq!(back.welcomed, Welcomed::Back);
            link = back.link;
            drop(inside);
            let again = stage.session.edit(link, &set, stage.now());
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
fn mirror(stage: &Stage, name: &str, pause: Duration) -> u64 {
    let mut connected = {
        let hub = &mut stage.session.lock().hub;
        let reads = rights(vec![allow(Right::ReadProject)]);
        hub.load_rights(&connector(name), reads, stage.now())
            .unwrap();
        hub.connect(arrival(name, guest(name)), stage.now())
            .unwrap()
    };
    let link = connected.link;
    let read = || {
        let (document, snapshot) = stage.session.read(link, stage.now());
        Mirror::from(document, &snapshot)
    };
    let mut copy = read();
    let subscribe = |after| {
        let hub = &mut stage.session.lock().hub;
        listen_after(hub, link, &[Topic::Document], after, stage.now());
    };
    subscribe(copy.up_to);
    let mut gaps = 0;
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let batch = stage
            .session
            .lock()
            .hub
            .read_events(link, 7, stage.now())
            .unwrap();
        let is_drained = !batch.has_more;
        if !copy.follow(&batch) {
            gaps += 1;
            copy = read();
            subscribe(copy.up_to);
            continue;
        }
        if is_drained && was_quiet {
            break;
        }
        if is_drained {
            connected.ear.wait_for_news(Duration::from_millis(5));
        }
        thread::sleep(pause);
    }
    assert_eq!(copy.document, stage.session.lock().document, "{name}");
    gaps
}

/// Одни работы считает, другие бросает, третьи останавливает по сигналу.
fn execute(stage: &Stage, seed: u64) {
    let mut dice = Dice::new(seed);
    let mut ear = stage.session.lock().hub.ear_for_executors();
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let run = {
            let hub = &mut stage.session.lock().hub;
            hub.start_next_job(&[PROBE], stage.now())
        };
        let Some(run) = run else {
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
            let hub = &mut stage.session.lock().hub;
            hub.report_job(&run, report, stage.now());
        }
        if dice.below(10) == 0 {
            drop(run);
            continue;
        }
        let was_told_to_stop = run.should_stop();
        let current = InputVersions::from([("media".to_owned(), dice.below(2))]);
        let mut inside = stage.session.lock();
        let settled = inside
            .hub
            .finish_job(run, Outcome::Done(None), &current, stage.now());
        assert!(!was_told_to_stop || settled == Settled::Stopped);
    }
}

fn order_and_cancel(stage: &Stage, name: &str, seed: u64) {
    let mut dice = Dice::new(seed);
    let link = stage.join(name, full_access());
    let need = Need::new(Right::Export);
    let mut ordered = Vec::new();
    while (ordered.len() as u64) < JOBS {
        let priorities = [Priority::Idle, Priority::Background, Priority::Interactive];
        let mut order = JobOrder::new(PROBE, *dice.pick(&priorities).unwrap());
        order.versions = InputVersions::from([("media".to_owned(), 1)]);
        let recent = &ordered[ordered.len().saturating_sub(3)..];
        if dice.below(2) == 0 {
            order.after = dice.pick(recent).copied().into_iter().collect();
        }
        let hub = &mut stage.session.lock().hub;
        match hub.order_job(link, &need, order, stage.now()) {
            Ok(id) => ordered.push(id),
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
            let _ = hub.cancel_job(link, *job, stage.now());
        }
    }
}

/// Берёт кадры, часть возвращает сам, часть бросает. Владелец тем временем то отзывает право, то выдаёт.
fn borrow(stage: &Stage, link: Link, seed: u64) -> Vec<ResourceId> {
    let mut dice = Dice::new(seed);
    let need = Need::new(Right::ReadFrames);
    let mut taken = Vec::new();
    for _ in 0..LEASES {
        let keep_for = Duration::from_micros(dice.below(300));
        let hub = &mut stage.session.lock().hub;
        match hub.lend(link, &need, picture(8, keep_for), stage.now()) {
            Ok(lease) => {
                taken.push(lease.id);
                if dice.below(2) == 0 {
                    let _ = hub.release(link, lease.id, stage.now());
                }
            }
            Err(refusal) => assert!(matches!(
                refusal.code,
                RefusalCode::Busy | RefusalCode::Forbidden
            )),
        }
    }
    taken
}

fn change_their_mind(stage: &Stage, owner: Link, subject: &str) {
    for step in 0..100 {
        let grants = if step % 2 == 0 {
            Vec::new()
        } else {
            full_access()
        };
        let rights = rights(grants);
        let hub = &mut stage.session.lock().hub;
        hub.set_rights(owner, &connector(subject), rights, stage.now())
            .unwrap();
    }
}

/// Служба: закрывает просроченное и освобождает возвращённое.
fn clean_up(stage: &Stage) {
    loop {
        let was_quiet = stage.is_quiet.load(Ordering::Acquire);
        let cleanup = {
            let hub = &mut stage.session.lock().hub;
            hub.tick(stage.now());
            hub.take_cleanup()
        };
        stage.returned.lock().unwrap().extend(cleanup.resources);
        if was_quiet {
            return;
        }
        thread::yield_now();
    }
}

#[test]
fn everything_adds_up_after_a_storm() {
    let mut tight = limits();
    tight.clients.guests = 100;
    tight.events.waiting = NonZeroUsize::new(16).unwrap();
    tight.events.kept = 10_000;
    tight.jobs.finished_kept = 10_000;
    tight.operations.answers = 10_000;
    let stage = Stage {
        session: Session::new(hub_with(tight)),
        clock: SystemClock::started_now(),
        is_quiet: AtomicBool::new(false),
        returned: Mutex::new(Vec::new()),
    };
    let owner = join_owner(&mut stage.session.lock().hub, stage.now());
    let borrower = stage.join("borrower", full_access());

    let (accepted, slow_gaps, borrowed) = thread::scope(|threads| {
        let active = QuietAtTheEnd(&stage);
        let quick = threads.spawn(|| mirror(&stage, "quick", Duration::ZERO));
        let slow = threads.spawn(|| mirror(&stage, "slow", Duration::from_millis(3)));
        let cleaner = threads.spawn(|| clean_up(&stage));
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
        let borrowing = threads.spawn(|| borrow(&stage, borrower, 6));
        change_their_mind(&stage, owner, "borrower");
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
        cleaner.join().unwrap();
        (accepted, slow.join().unwrap(), borrowed)
    });

    let mut inside = stage.session.lock();
    // Каждая принятая правка применена один раз, сколько бы её ни повторяли.
    let keys: BTreeSet<&String> = inside.applied.iter().map(|(_, key)| key).collect();
    assert_eq!(keys.len(), inside.applied.len());
    assert_eq!(keys.len() as u64, accepted);
    assert_eq!(inside.document.revision, accepted);
    assert!(
        slow_gaps > 0,
        "очередь ни разу не переполнилась: проверка пуста"
    );

    // Каждая работа кончилась, и рассказано об этом ровно один раз.
    let now = stage.now();
    let hub = &mut inside.hub;
    let jobs = hub.snapshot(owner, now).unwrap().jobs;
    assert_eq!(jobs.len() as u64, 2 * JOBS);
    let unfinished = jobs.iter().filter(|job| !job.state.is_over());
    assert_eq!(unfinished.count(), 0);
    let mut roomy = hub.limits().clone();
    roomy.events.waiting = NonZeroUsize::new(100_000).unwrap();
    hub.set_limits(roomy);
    listen_after(hub, owner, &[Topic::Jobs], EventNumber(0), now);
    let heard = hear(hub, owner, now);
    assert_eq!(heard.gap, None);
    let mut endings: BTreeMap<JobId, u32> = BTreeMap::new();
    for body in bodies(&heard) {
        if let EventBody::Job { job } = body {
            *endings.entry(job.id).or_default() += 1;
        }
    }
    assert_eq!(endings.len(), jobs.len());
    assert!(endings.values().all(|times| *times == 1));

    // Каждый отданный кадр вернулся ровно один раз.
    hub.disconnect(borrower, now);
    let mut returned = stage.returned.lock().unwrap();
    returned.extend(hub.take_cleanup().resources);
    assert_eq!(returned.len(), borrowed.len());
    let unique: BTreeSet<ResourceId> = returned.iter().copied().collect();
    assert_eq!(unique, borrowed.into_iter().collect());
}
