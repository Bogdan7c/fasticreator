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
    few.jobs.waiting_per_client = 5;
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
    let mut unrelated = versions(1);
    unrelated.insert("media:8".to_owned(), 99);
    let (fresh, settled) = finish(&mut hub, &unrelated);
    assert_eq!(settled, Settled::Accepted, "чужой вход ему не важен");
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

/// Предел времени не считает паузу: пока идёт показ, работа не виновата.
#[test]
fn limits_stop_a_job_and_say_which_one() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let mut limited = order(PROBE, Priority::Background);
    limited.limits = JobLimits {
        run_ms: Some(10_000),
        memory_bytes: Some(1000),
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
    let mut ear = hub.ear_for_executors();
    let crashed = std::thread::spawn(move || {
        let _held = run;
        std::panic::panic_any("исполнитель упал");
    });
    assert!(crashed.join().is_err());
    assert!(ear.has_news(), "остальные исполнители разбужены");
    assert!(hub.start_next_job(&[PROBE], at(1)).is_none());
    let reason = reason_of(state(&mut hub, owner, job));
    assert_eq!(reason, reasons::JOB_EXECUTOR_LOST);
    let reason = reason_of(state(&mut hub, owner, after));
    assert_eq!(reason, reasons::JOB_DEPENDENCY_FAILED);
}

#[test]
fn an_executor_sleeps_until_there_is_work() {
    let hub = std::sync::Mutex::new(hub());
    let mut ear = hub.lock().unwrap().ear_for_executors();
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
    assert_eq!(settled, Settled::Failed);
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
    hub.set_rights(owner, maker.client(), Rights::default(), at(1))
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
