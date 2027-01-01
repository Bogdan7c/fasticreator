//! Работы: порядок, зависимости, пределы, отмена и судьба результата.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

const PROBE: &str = "media.probe";
const PROXY: &str = "media.proxy";

fn order(kind: &str, priority: Priority) -> JobOrder {
    JobOrder::new(kind, priority)
}

fn own(hub: &mut Hub, order: JobOrder) -> JobId {
    hub.order_own_job(order, at(0)).unwrap()
}

fn next(hub: &mut Hub, now: Now) -> JobRun {
    hub.start_next_job(&[PROBE, PROXY], now).unwrap()
}

fn done(hub: &mut Hub, run: JobRun, now: Now) {
    let settled = hub.finish_job(run, Outcome::Done(None), &InputVersions::new(), now);
    assert_eq!(settled, Settled::Accepted);
}

/// Исполнитель заметил сигнал и остановился.
fn stopped(hub: &mut Hub, run: JobRun, now: Now) {
    let settled = hub.finish_job(run, Outcome::Stopped, &InputVersions::new(), now);
    assert_eq!(settled, Settled::Stopped);
}

fn state(hub: &mut Hub, owner: Link, job: JobId) -> JobState {
    hub.job(owner, job, Now::default()).unwrap().state
}

fn reason_of(state: JobState) -> String {
    let JobState::Failed { refusal } = state else {
        panic!("ждали срыва, а не {state:?}");
    };
    refusal.reason.unwrap().into()
}

/// Срочное идёт вперёд, но у фонового есть своя очередь, а у запаса — нет.
#[test]
fn urgent_work_goes_first_but_background_is_not_starved() {
    let mut hub = hub();
    let spare = own(&mut hub, order(PROXY, Priority::Idle));
    let background: Vec<JobId> = (0..2)
        .map(|_| own(&mut hub, order(PROXY, Priority::Background)))
        .collect();
    let mut started = Vec::new();
    for _ in 0..12 {
        // Срочные не кончаются.
        own(&mut hub, order(PROBE, Priority::Interactive));
        let run = next(&mut hub, at(1));
        started.push(run.id());
        done(&mut hub, run, at(1));
    }
    let places: Vec<usize> = background
        .iter()
        .map(|job| started.iter().position(|id| id == job).unwrap())
        .collect();
    assert_eq!(places, [3, 7], "после каждых трёх срочных — одна фоновая");
    assert!(!started.contains(&spare));
    while let Some(run) = hub.start_next_job(&[PROBE], at(2)) {
        done(&mut hub, run, at(2));
    }
    assert_eq!(next(&mut hub, at(2)).id(), spare);
}

/// Десяток работ одного клиента не держит остальных, а сверх предела он их и не поставит.
#[test]
fn one_client_does_not_hold_the_queue() {
    let mut few = limits();
    few.jobs.waiting_per_connector = 5;
    let mut hub = hub_with(few);
    let grants = || vec![allow(Right::ReadSources)];
    let greedy = join_guest(&mut hub, "greedy", grants(), at(0));
    let modest = join_guest(&mut hub, "modest", grants(), at(0));
    let need = Need::new(Right::ReadSources);
    let ask = |hub: &mut Hub, link| {
        hub.order_job(link, &need, order(PROBE, Priority::Interactive), at(0))
    };
    for _ in 0..5 {
        ask(&mut hub, greedy).unwrap();
    }
    let full = (RefusalCode::Busy, reasons::JOB_QUEUE_FULL.to_owned());
    assert_eq!(code(ask(&mut hub, greedy)), full);
    let first = next(&mut hub, at(1));
    let wanted = ask(&mut hub, modest).unwrap();
    assert_eq!(next(&mut hub, at(1)).id(), wanted);
    // Идущая место в очереди уже освободила.
    assert!(ask(&mut hub, greedy).is_ok());
    drop(first);
}

/// Номер клиента при каждом подключении новый, а предел очереди тот же: переподключением его не обойти, и вперёд
/// других от него не попасть.
#[test]
fn reconnecting_does_not_lengthen_the_queue() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = || vec![allow(Right::Export)];
    let modest = join_guest(&mut hub, "modest", grants(), at(0));
    let mut link = join_guest(&mut hub, "restless", grants(), at(0));
    let need = Need::new(Right::Export);
    let mut lasting = order(PROBE, Priority::Background);
    lasting.when_client_leaves = WhenClientLeaves::Finish;
    let most = hub.limits().jobs.waiting_per_connector;
    let mut accepted = 0;
    for _ in 0..100 {
        while hub.order_job(link, &need, lasting.clone(), at(0)).is_ok() {
            accepted += 1;
        }
        hub.disconnect(link, at(0));
        link = join_again(&mut hub, "restless", at(0));
    }
    assert_eq!(accepted, most);
    // Очередь держит и число ушедших, которых ядро обязано помнить.
    let clients = &hub.limits().clients;
    let most_known = clients.guests + clients.remembered + most + 1;
    let known = hub.snapshot(owner, at(0)).unwrap().participants.len();
    assert!(known <= most_known, "{known} участников");

    let first = next(&mut hub, at(1));
    let wanted = hub.order_job(modest, &need, lasting.clone(), at(1));
    // Место освободилось, и его занял новый номер того же коннектора.
    hub.order_job(link, &need, lasting, at(1)).unwrap();
    assert_eq!(next(&mut hub, at(1)).id(), wanted.unwrap());
    drop(first);
}

#[test]
fn work_waits_for_what_it_stands_on() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let base = own(&mut hub, order(PROXY, Priority::Idle));
    own(&mut hub, order(PROXY, Priority::Background));
    let mut urgent = order(PROBE, Priority::Interactive);
    urgent.after = vec![base];
    let urgent = own(&mut hub, urgent);
    let mut last = order(PROBE, Priority::Background);
    last.after = vec![base, urgent];
    let last = own(&mut hub, last);
    assert_eq!(
        code(hub.start_job(urgent, at(0))),
        (RefusalCode::NotReady, reasons::JOB_NOT_READY.to_owned())
    );
    // Основа срочной работы сама становится срочной и обходит фоновую.
    let run = next(&mut hub, at(1));
    assert_eq!(run.id(), base);
    done(&mut hub, run, at(1));
    let run = next(&mut hub, at(1));
    assert_eq!(run.id(), urgent);
    let failure = Outcome::Failed(Refusal::new(RefusalCode::Failed));
    let settled = hub.finish_job(run, failure, &InputVersions::new(), at(2));
    assert_eq!(settled, Settled::Failed);
    assert_eq!(
        reason_of(state(&mut hub, owner, last)),
        reasons::JOB_DEPENDENCY_FAILED
    );

    // Опереться на сорванное или небывалое нельзя.
    let mut hopeless = order(PROBE, Priority::Interactive);
    hopeless.after = vec![urgent];
    let failed = reasons::JOB_DEPENDENCY_FAILED.to_owned();
    let refusal = code(hub.order_own_job(hopeless.clone(), at(2)));
    assert_eq!(refusal, (RefusalCode::Failed, failed));
    hopeless.after = vec![JobId(999)];
    let refusal = code(hub.order_own_job(hopeless, at(2)));
    assert_eq!(refusal.0, RefusalCode::NotFound);
}

/// Срочность доходит до основы через все ступени, но только по своим работам: чужую очередь гость не двигает, а о
/// невидимой ему работе не узнаёт.
#[test]
fn a_guest_hurries_only_its_own_work() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let sees = vec![allow(Right::Export), allow(Right::ReadProject)];
    let viewer = join_guest(&mut hub, "viewer", sees, at(0));
    let blind = join_guest(&mut hub, "blind", vec![allow(Right::Export)], at(0));
    let need = Need::new(Right::Export);
    let standing_on = |after: &[JobId], priority| JobOrder {
        after: after.to_vec(),
        ..order(PROBE, priority)
    };
    let priority = |hub: &mut Hub, job| hub.job(owner, job, at(0)).unwrap().priority;

    let foreign = own(&mut hub, order(PROXY, Priority::Idle));
    let urgent = standing_on(&[foreign], Priority::Interactive);
    let hidden = code(hub.order_job(blind, &need, urgent.clone(), at(0)));
    let absent = standing_on(&[JobId(999)], Priority::Interactive);
    assert_eq!(hidden, code(hub.order_job(blind, &need, absent, at(0))));
    assert_eq!(hidden.0, RefusalCode::NotFound);
    hub.order_job(viewer, &need, urgent, at(0)).unwrap();
    assert_eq!(priority(&mut hub, foreign), Priority::Idle);

    let idle = |after: &[JobId]| standing_on(after, Priority::Idle);
    let base = hub.order_job(viewer, &need, idle(&[foreign]), at(0));
    let base = base.unwrap();
    let step = hub.order_job(viewer, &need, idle(&[base]), at(0)).unwrap();
    let urgent = standing_on(&[step], Priority::Interactive);
    hub.order_job(viewer, &need, urgent, at(0)).unwrap();
    assert_eq!(priority(&mut hub, step), Priority::Interactive);
    assert_eq!(priority(&mut hub, base), Priority::Interactive);
    assert_eq!(priority(&mut hub, foreign), Priority::Idle);

    // Владелец распоряжается любой работой.
    let urgent = standing_on(&[base], Priority::Interactive);
    hub.order_job(owner, &need, urgent, at(0)).unwrap();
    let direct = standing_on(&[foreign], Priority::Interactive);
    hub.order_job(owner, &need, direct, at(0)).unwrap();
    assert_eq!(priority(&mut hub, foreign), Priority::Interactive);
}

/// Пока считали, файл заменили. Готовый результат уже не о том.
#[test]
fn a_late_result_does_not_overwrite_new_work() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    listen(&mut hub, owner, &[Topic::Jobs], at(0));
    let versions = |media: u64| InputVersions::from([("media:7".to_owned(), media)]);
    let mut probe = order(PROBE, Priority::Interactive);
    probe.versions = versions(1);
    let finish = |hub: &mut Hub, current: &InputVersions| {
        let id = own(hub, probe.clone());
        let run = next(hub, at(1));
        assert_eq!(run.versions(), &versions(1));
        let result = Outcome::Done(Some(24.into()));
        (id, hub.finish_job(run, result, current, at(2)))
    };
    let (fresh, settled) = finish(&mut hub, &versions(1));
    assert_eq!(settled, Settled::Accepted);
    let mut with_one_more = versions(1);
    with_one_more.insert("media:8".to_owned(), 99);
    let (_, settled) = finish(&mut hub, &with_one_more);
    assert_eq!(settled, Settled::Outdated, "этого входа считавший не видел");
    let (stale, settled) = finish(&mut hub, &versions(2));
    assert_eq!(settled, Settled::Outdated);
    let (_, settled) = finish(&mut hub, &InputVersions::new());
    assert_eq!(settled, Settled::Outdated, "файл убрали из проекта");

    let result = Some(24.into());
    assert_eq!(state(&mut hub, owner, fresh), JobState::Done { result });
    assert_eq!(state(&mut hub, owner, stale), JobState::Outdated);
    let heard = hear(&mut hub, owner, at(2));
    let is_told = bodies(&heard).into_iter().any(|body| {
        matches!(body, EventBody::Job { job } if job.id == stale && job.state == JobState::Outdated)
    });
    assert!(is_told, "об отброшенном результате рассказано");
}

#[test]
fn cancelling_waits_for_the_executor() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = vec![allow(Right::ReadSources), allow(Right::ReadProject)];
    let client = join_guest(&mut hub, "client", grants, at(0));
    let need = Need::new(Right::ReadSources);
    let probe = order(PROBE, Priority::Interactive);
    let running = hub.order_job(client, &need, probe.clone(), at(0)).unwrap();
    let waiting = hub.order_job(client, &need, probe, at(0)).unwrap();
    let foreign = own(&mut hub, order(PROXY, Priority::Idle));
    let run = next(&mut hub, at(1));
    let flag = run.stop_flag();
    assert!(!flag.is_raised());

    hub.cancel_job(client, waiting, at(2)).unwrap();
    assert_eq!(state(&mut hub, owner, waiting), JobState::Cancelled);
    let refusal = code(hub.cancel_job(client, foreign, at(2)));
    assert_eq!(refusal.0, RefusalCode::Forbidden, "видит, но не хозяин");
    hub.cancel_job(client, running, at(2)).unwrap();
    assert!(flag.is_raised());
    assert_eq!(state(&mut hub, owner, running), JobState::Stopping);
    // Результат опередил остановку, но его уже не ждут.
    let result = Outcome::Done(Some("late".into()));
    let settled = hub.finish_job(run, result, &InputVersions::new(), at(3));
    assert_eq!(settled, Settled::Stopped);
    assert_eq!(state(&mut hub, owner, running), JobState::Cancelled);
    let over = (RefusalCode::NotAllowedHere, reasons::JOB_IS_OVER.to_owned());
    assert_eq!(code(hub.cancel_job(client, running, at(3))), over);

    let mut solid = order(PROBE, Priority::Interactive);
    solid.can_cancel = false;
    let solid = own(&mut hub, solid);
    let refusal = code(hub.cancel_job(owner, solid, at(3)));
    assert_eq!(refusal.1, reasons::JOB_NOT_CANCELLABLE);
}

/// Видео уже лежит в файле, когда приходит отмена, а следом отзывают и право. Это случилось, и рассказывают правду. Исполнитель
/// при этом узнал об отмене сразу, а не при следующем взгляде.
#[test]
fn what_already_happened_is_stronger_than_a_cancel() {
    for (result, expected) in [
        (ResultIs::OnItsOwn, Settled::Accepted),
        (ResultIs::ForItsProject, Settled::Stopped),
    ] {
        let mut hub = hub();
        let owner = join_owner(&mut hub, at(0));
        let grants = vec![allow(Right::ReadSources), allow(Right::ReadProject)];
        let client = join_guest(&mut hub, "client", grants, at(0));
        let video = JobOrder {
            result,
            ..order(PROBE, Priority::Interactive)
        };
        let need = Need::new(Right::ReadSources);
        let job = hub.order_job(client, &need, video, at(0)).unwrap();
        let run = next(&mut hub, at(1));
        let mut ear = hub.ear_for_executors(&[PROBE]);
        assert!(!ear.has_news());
        hub.cancel_job(client, job, at(2)).unwrap();
        assert!(ear.has_news(), "исполнителя не позвали");
        let none = Rights::read(&DiskFiles, Vec::new());
        let connector = ConnectorId::new("client").unwrap();
        hub.set_rights(owner, &connector, none, at(2)).unwrap();
        let written = Outcome::Done(Some("film.mp4".into()));
        let settled = hub.finish_job(run, written.clone(), &InputVersions::new(), at(3));
        assert_eq!(settled, expected, "{result:?}");
        let Outcome::Done(output) = written else {
            unreachable!()
        };
        let told = match expected {
            Settled::Accepted => JobState::Done { result: output },
            _ => JobState::Cancelled,
        };
        assert_eq!(state(&mut hub, owner, job), told);
    }
}

/// Предел времени не считает паузу: пока идёт показ, работа не виновата.
#[test]
fn limits_stop_a_job_and_say_which_one() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let mut limited = order(PROBE, Priority::Background);
    limited.limits = JobLimits {
        run_ms: Some(10_000),
        memory_bytes: Some(1000),
        ..JobLimits::default()
    };
    let slow = own(&mut hub, limited.clone());
    let run = next(&mut hub, at(0));
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(10)));
    hub.pause_job(&run, at(4)).unwrap();
    assert_eq!(state(&mut hub, owner, slow), JobState::Paused);
    hub.tick(at(100));
    assert!(!run.should_stop());
    let twice = code(hub.pause_job(&run, at(100)));
    assert_eq!(twice.1, reasons::JOB_WRONG_STATE);
    hub.resume_job(&run, at(100)).unwrap();
    assert!(hub.resume_job(&run, at(100)).is_err());
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(106)));
    hub.tick(at(105));
    assert!(!run.should_stop());
    hub.tick(at(106));
    assert!(run.should_stop());
    stopped(&mut hub, run, at(107));
    let over = hub.job(owner, slow, at(107)).unwrap();
    assert_eq!(over.cost.run_ms, 11_000, "вместе с остановкой");
    assert_eq!(reason_of(over.state), reasons::JOB_TIME_LIMIT);

    let hungry = own(&mut hub, limited);
    let run = next(&mut hub, at(107));
    let report = |memory_bytes| Report {
        progress: Some(0.5),
        memory_bytes,
    };
    hub.report_job(&run, report(1000), at(107));
    assert!(!run.should_stop());
    let half = JobState::Running {
        progress: Some(0.5),
    };
    assert_eq!(state(&mut hub, owner, hungry), half);
    hub.report_job(&run, report(1001), at(107));
    assert!(run.should_stop());
    stopped(&mut hub, run, at(108));
    let reason = reason_of(state(&mut hub, owner, hungry));
    assert_eq!(reason, reasons::JOB_MEMORY_LIMIT);
}

/// Исполнитель упал посреди работы: она срывается, а не «считается» вечно.
#[test]
fn a_lost_executor_is_noticed() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let job = own(&mut hub, order(PROBE, Priority::Interactive));
    let mut after = order(PROBE, Priority::Interactive);
    after.after = vec![job];
    let after = own(&mut hub, after);
    let run = next(&mut hub, at(0));
    let mut ear = hub.ear_for_tick();
    let crashed = std::thread::spawn(move || {
        let _held = run;
        std::panic::panic_any("исполнитель упал");
    });
    assert!(crashed.join().is_err());
    assert!(ear.has_news(), "сессия закроет её сама");
    assert!(hub.start_next_job(&[PROBE], at(1)).is_none());
    let reason = reason_of(state(&mut hub, owner, job));
    assert_eq!(reason, reasons::JOB_EXECUTOR_LOST);
    let reason = reason_of(state(&mut hub, owner, after));
    assert_eq!(reason, reasons::JOB_DEPENDENCY_FAILED);
}

/// Упал единственный исполнитель, и за работами больше никто не придёт. Сессия узнаёт об этом сама: её будят, и
/// ближайший срок уже наступил.
#[test]
fn a_lost_executor_is_noticed_without_other_executors() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let maker = join_guest(&mut hub, "maker", vec![allow(Right::Export)], at(0));
    let mut export = order("export.video", Priority::Background);
    export.when_client_leaves = WhenClientLeaves::Finish;
    let need = Need::new(Right::Export);
    let job = hub.order_job(maker, &need, export, at(0)).unwrap();
    let run = hub.start_job(job, at(1)).unwrap();
    let mut after = order(PROBE, Priority::Background);
    after.after = vec![job];
    let after = own(&mut hub, after);
    hub.disconnect(maker, at(2));
    assert_eq!(hub.next_deadline(), None);
    let mut ear = hub.ear_for_tick();

    std::thread::scope(|threads| {
        let sleeping = threads.spawn(|| ear.wait_for_news(Duration::from_secs(60)));
        drop(run);
        assert!(sleeping.join().unwrap(), "сессию разбудили");
    });
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(2)));
    hub.tick(at(3));
    let reason = reason_of(state(&mut hub, owner, job));
    assert_eq!(reason, reasons::JOB_EXECUTOR_LOST);
    let reason = reason_of(state(&mut hub, owner, after));
    assert_eq!(reason, reasons::JOB_DEPENDENCY_FAILED);
    // Больше ничто не держит место ушедшего заказчика.
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(63)));
}

#[test]
fn an_executor_sleeps_until_there_is_work() {
    let hub = std::sync::Mutex::new(hub());
    let mut ear = hub.lock().unwrap().ear_for_executors(&[PROBE, PROXY]);
    let base = own(&mut hub.lock().unwrap(), order(PROXY, Priority::Background));
    assert!(ear.has_news());
    let mut waiting = order(PROBE, Priority::Interactive);
    waiting.after = vec![base];
    let waiting = own(&mut hub.lock().unwrap(), waiting);
    ear.has_news();
    let (found_nothing, nothing_yet) = std::sync::mpsc::channel();
    std::thread::scope(|threads| {
        let hub = &hub;
        let probing = threads.spawn(move || {
            loop {
                let run = hub.lock().unwrap().start_next_job(&[PROBE], at(1));
                match run {
                    Some(run) => return run,
                    None => {
                        found_nothing.send(()).unwrap();
                        assert!(ear.wait_for_news(Duration::from_secs(20)), "не разбудили");
                    }
                }
            }
        });
        nothing_yet.recv().unwrap();
        let mut inside = hub.lock().unwrap();
        let run = inside.start_next_job(&[PROXY], at(1)).unwrap();
        done(&mut inside, run, at(1));
        drop(inside);
        assert_eq!(probing.join().unwrap().id(), waiting);
    });
}

/// История законченных ограничена, и «забыл» отличается от «не было».
#[test]
fn finished_jobs_are_forgotten_honestly() {
    let mut few = limits();
    few.jobs.finished_kept = 2;
    let mut hub = hub_with(few);
    let owner = join_owner(&mut hub, at(0));
    let jobs: Vec<JobId> = (0..4)
        .map(|_| {
            let id = own(&mut hub, order(PROBE, Priority::Interactive));
            let run = next(&mut hub, at(0));
            done(&mut hub, run, at(0));
            id
        })
        .collect();
    let snapshot = hub.snapshot(owner, at(0)).unwrap();
    let kept: Vec<JobId> = snapshot.jobs.iter().map(|job| job.id).collect();
    assert_eq!(kept, jobs[2..]);
    let forgotten = code(hub.job(owner, jobs[0], at(0)));
    let expected = reasons::JOB_FORGOTTEN.to_owned();
    assert_eq!(forgotten, (RefusalCode::OutcomeUnknown, expected));
    let never = code(hub.job(owner, JobId(77), at(0)));
    assert_eq!(never.0, RefusalCode::NotFound);
}

/// Счёт работ запуска начат не с нуля: номер до начала счёта — не «забыл, чем кончилась», а «не было».
#[test]
fn a_number_from_before_the_count_was_never_a_job() {
    let mut hub = hub_with(limits());
    hub.count_handles_from(100);
    let owner = join_owner(&mut hub, at(0));
    for number in [1, 7, 100] {
        let never = code(hub.job(owner, JobId(number), at(0)));
        assert_eq!(never.0, RefusalCode::NotFound, "{number}");
    }
}

#[test]
fn progress_is_told_now_and_then() {
    let mut calm = limits();
    calm.jobs.progress_every = Duration::from_secs(1);
    let mut hub = hub_with(calm);
    let owner = join_owner(&mut hub, at(0));
    let id = own(&mut hub, order(PROBE, Priority::Interactive));
    let run = next(&mut hub, at(0));
    listen(&mut hub, owner, &[Topic::Jobs], at(0));
    let tell = |hub: &mut Hub, progress, milliseconds| {
        let now = Now {
            running: Duration::from_millis(milliseconds),
            ..at(0)
        };
        let report = Report {
            progress: Some(progress),
            memory_bytes: 0,
        };
        hub.report_job(&run, report, now);
    };
    for step in 0..100_u8 {
        tell(&mut hub, f32::from(step) / 100.0, u64::from(step) * 30);
    }
    let heard = hear(&mut hub, owner, at(3));
    assert_eq!(heard.events.len(), 2, "раз в секунду, а не сто раз");
    // Исполнитель замолчал, и последнее его слово ещё не сказано: за ним придёт сторож.
    let due = Duration::from_millis(3_040);
    assert_eq!(hub.next_deadline(), Some(due));
    hub.tick(Now {
        running: due,
        ..at(0)
    });
    let heard = hear(&mut hub, owner, at(4));
    let [EventBody::Job { job, .. }] = bodies(&heard)[..] else {
        panic!("о последней доле не сказали: {heard:?}");
    };
    let progress = Some(0.99);
    assert_eq!(job.state, JobState::Running { progress });
    assert_eq!(hub.next_deadline(), None, "второй раз о том же не говорят");
    // Снимок знает последнее слово исполнителя.
    let progress = Some(0.99);
    assert_eq!(state(&mut hub, owner, id), JobState::Running { progress });
    tell(&mut hub, 7.0, 5000);
    let progress = Some(1.0);
    assert_eq!(state(&mut hub, owner, id), JobState::Running { progress });
    tell(&mut hub, f32::NAN, 7000);
    let unknown = JobState::Running { progress: None };
    assert_eq!(state(&mut hub, owner, id), unknown);
}

/// Срок права вышел, пока считали, а уборка ещё не проходила. Готовое всё равно не принимается.
#[test]
fn a_result_made_under_an_expired_right_is_not_accepted() {
    let mut hub = hub();
    let mut brief = allow(Right::Export);
    brief.scope.until = Some(START + 5);
    let link = join_guest(&mut hub, "maker", vec![brief], at(0));
    let need = Need::new(Right::Export);
    let job = order(PROBE, Priority::Interactive);
    let job = hub.order_job(link, &need, job, at(0)).unwrap();
    let run = next(&mut hub, at(0));
    assert!(!run.should_stop());
    let settled = hub.finish_job(run, Outcome::Done(None), &InputVersions::new(), at(5));
    // Той же дорогой, что и отобранное право: работу остановили, а готовое не взяли.
    assert_eq!(settled, Settled::Stopped);
    let owner = join_owner(&mut hub, at(5));
    let reason = reason_of(state(&mut hub, owner, job));
    assert_eq!(reason, reasons::EXPIRED);
}

/// Итог чужой работы виден, но её результат и подробности ошибки — содержимое.
#[test]
fn a_result_is_shown_to_those_who_may_read_it() {
    let mut hub = hub();
    let mut grants = vec![allow(Right::Export)];
    let maker = join_guest(&mut hub, "maker", grants.clone(), at(0));
    grants = vec![allow(Right::ReadProject)];
    let viewer = join_guest(&mut hub, "viewer", grants, at(0));
    let blind = join_guest(&mut hub, "blind", Vec::new(), at(0));
    let need = Need::new(Right::Export);
    let job = hub
        .order_job(maker, &need, order(PROBE, Priority::Interactive), at(0))
        .unwrap();
    let run = next(&mut hub, at(0));
    let path = Some(Value::from("/films/wedding.mp4"));
    let result = Outcome::Done(path.clone());
    let settled = hub.finish_job(run, result, &InputVersions::new(), at(0));
    assert_eq!(settled, Settled::Accepted);
    let full = JobState::Done { result: path };
    assert_eq!(hub.job(maker, job, at(0)).unwrap().state, full);
    let bare = JobState::Done { result: None };
    assert_eq!(hub.job(viewer, job, at(0)).unwrap().state, bare);
    let refusal = code(hub.job(blind, job, at(0)));
    assert_eq!(refusal.0, RefusalCode::NotFound);

    // Право, по которому работу заказали, забрали: пути не увидит и заказчик.
    let owner = join_owner(&mut hub, at(0));
    hub.set_rights(owner, &connector("maker"), Rights::default(), at(1))
        .unwrap();
    assert_eq!(hub.job(maker, job, at(1)).unwrap().state, bare);
}

/// Работа из закрытого проекта досчиталась, когда открыт уже другой, и номера у работ совпали.
#[test]
fn a_result_from_a_closed_session_is_not_mixed_up() {
    let mut former = hub();
    own(&mut former, order(PROBE, Priority::Interactive));
    let late = next(&mut former, at(0));
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let job = own(&mut hub, order(PROBE, Priority::Interactive));
    let run = next(&mut hub, at(0));
    assert_eq!(late.id(), job);
    assert!(hub.pause_job(&late, at(0)).is_err());
    let result = Outcome::Done(Some("другой фильм".into()));
    let settled = hub.finish_job(late, result, &InputVersions::new(), at(0));
    assert_eq!(settled, Settled::Stopped);
    let running = JobState::Running { progress: None };
    assert_eq!(state(&mut hub, owner, job), running);
    done(&mut hub, run, at(0));
}

/// Сессии больше нет, а исполнитель ещё считает.
#[test]
fn work_stops_with_the_session() {
    let mut hub = hub();
    own(&mut hub, order(PROBE, Priority::Interactive));
    let run = next(&mut hub, at(0));
    drop(hub);
    assert!(run.should_stop());
}

/// Момент с точностью до миллисекунды.
fn moment(milliseconds: u64) -> Now {
    Now {
        running: Duration::from_millis(milliseconds),
        ..at(0)
    }
}

/// Работа, которой можно молчать десять секунд.
fn may_be_silent(kind: &str) -> JobOrder {
    JobOrder {
        limits: JobLimits {
            silent_ms: Some(10_000),
            ..JobLimits::default()
        },
        ..order(kind, Priority::Interactive)
    }
}

/// Приходит ко всем срокам ядра до этого мига и отвечает, когда работе велели остановиться.
fn stopped_at(hub: &mut Hub, run: &JobRun, until: u64) -> Option<u64> {
    while let Some(due) = hub.next_deadline() {
        let due = u64::try_from(due.as_millis()).unwrap();
        if due > until {
            return None;
        }
        hub.tick(moment(due));
        if run.should_stop() {
            return Some(due);
        }
    }
    None
}

/// Меряют молчание, а не время: честная работа идёт хоть сутки, а замолчавшую останавливают и говорят почему. Доля и шаг — одинаково признаки жизни.
#[test]
fn a_silent_work_is_stopped_and_a_long_one_is_not() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let job = own(&mut hub, may_be_silent(PROBE));
    // Очередь — не молчание.
    hub.tick(moment(60_000));
    let run = next(&mut hub, moment(60_000));
    let pulse = run.pulse();
    let mut now = 60_000;
    for step in 0..1_000 {
        now += 9_000;
        assert_eq!(stopped_at(&mut hub, &run, now), None, "{now}");
        if step % 2 == 0 {
            pulse.beat();
        } else {
            hub.report_job(&run, Report::default(), moment(now));
        }
    }
    let stopped = stopped_at(&mut hub, &run, now + 60_000).expect("молчания не заметили");
    let silent = stopped - now;
    assert!((10_000..=12_500).contains(&silent), "{silent}");
    assert_eq!(state(&mut hub, owner, job), JobState::Stopping);
    self::stopped(&mut hub, run, moment(stopped));
    let JobState::Failed { refusal } = state(&mut hub, owner, job) else {
        panic!("замолчавшая работа кончилась не отказом");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::JOB_SILENT));
    assert_eq!(refusal.details["seconds"], 10);
    assert_eq!(hub.next_deadline(), None);
}

/// Стоять на паузе и ставить готовое на место — не молчать. Отсчёт начинается, когда работа снова идёт.
#[test]
fn a_paused_work_is_not_silent() {
    let mut hub = hub();
    own(&mut hub, may_be_silent(PROBE));
    let run = next(&mut hub, at(0));
    hub.pause_job(&run, moment(9_000)).unwrap();
    assert_eq!(stopped_at(&mut hub, &run, 1_000_000), None);
    hub.resume_job(&run, moment(1_000_000)).unwrap();
    assert_eq!(stopped_at(&mut hub, &run, 1_009_000), None);
    let stopped = stopped_at(&mut hub, &run, 1_020_000).unwrap();
    assert!(stopped >= 1_010_000, "{stopped}");
}

/// Звонок у каждого свой: чужая работа не будит никого, а новости одной работы слышит только она.
#[test]
fn everyone_hears_only_about_his_own() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let mut probing = hub.ear_for_executors(&[PROBE]);
    let mut making = hub.ear_for_executors(&[PROXY]);
    let mut overseer = hub.ear_for_overseers();
    let probe = own(&mut hub, order(PROBE, Priority::Interactive));
    assert!(probing.has_news() && !making.has_news() && !overseer.has_news());
    let after = JobOrder {
        after: vec![probe],
        ..order(PROXY, Priority::Interactive)
    };
    own(&mut hub, after);
    assert!(!making.has_news(), "начинать её ещё рано");
    let run = next(&mut hub, at(0));
    let mut own_ear = run.ear();
    for _ in 0..100 {
        run.waker().wake();
        hub.report_job(&run, Report::default(), at(0));
    }
    assert!(own_ear.has_news());
    assert!(!probing.has_news() && !making.has_news() && !overseer.has_news());
    done(&mut hub, run, at(1));
    assert!(making.has_news(), "её основа готова");
    assert!(!probing.has_news());

    let probe = own(&mut hub, order(PROBE, Priority::Interactive));
    let run = hub.start_next_job(&[PROBE], at(1)).unwrap();
    let mut own_ear = run.ear();
    let _ = (probing.has_news(), making.has_news());
    hub.cancel_job(owner, probe, at(1)).unwrap();
    assert!(own_ear.has_news(), "сама работа");
    assert!(overseer.has_news(), "и тот, кто за ней смотрит");
    assert!(!making.has_news());
    stopped(&mut hub, run, at(1));
}

/// Номера, которые клиенты держат у себя, считаются с заданного: у нового запуска ядра под ними не окажется чужого.
#[test]
fn jobs_and_leases_are_numbered_from_the_given_one() {
    let mut hub = hub();
    hub.count_handles_from(500);
    let job = own(&mut hub, order(PROXY, Priority::Background));
    assert_eq!(job, JobId(501));
    let link = join_guest(&mut hub, "viewer", vec![allow(Right::ReadFrames)], at(0));
    let need = Need::new(Right::ReadFrames);
    let offer = picture(1, Duration::from_secs(5));
    assert_eq!(
        hub.lend(link, &need, offer, at(0)).unwrap().id,
        ResourceId(501)
    );
}

/// Поручение живёт дольше работы, поэтому о конце заказчику говорит отметка: и о сданной, и об отменённой раньше, чем за неё взялись.
#[test]
fn an_errand_is_marked_the_moment_its_work_is_over() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let marked = |over: &Over| JobOrder {
        errand: Some(Errand::new(()).marking(over.clone())),
        ..order(PROBE, Priority::Interactive)
    };
    let (carried, waiting) = (Over::default(), Over::default());
    own(&mut hub, marked(&carried));
    let queued = own(&mut hub, marked(&waiting));
    let mut run = next(&mut hub, at(1));
    // Поручение у исполнителя и переживёт работу.
    let _errand = run.take_errand().unwrap();
    assert!(!carried.is_so() && !waiting.is_so());
    done(&mut hub, run, at(1));
    assert!(carried.is_so() && !waiting.is_so());
    hub.cancel_job(owner, queued, at(2)).unwrap();
    assert!(waiting.is_so());
}
