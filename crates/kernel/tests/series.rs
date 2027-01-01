//! Заказ из нескольких работ: заводят все или ни одной, в очереди он занимает одно место, помнят и отзывают его целиком.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow, code,
    desk::{Client, Desk, capability, film, settings},
    grant, operation,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

const IMPORT: &str = "files.import";
const ONE: &str = "files.check";

/// Считает, сколько поручений уже освободили и сколько из них пропало, так и не став работами.
struct Baggage {
    freed: Arc<AtomicU32>,
    unborn: Arc<AtomicU32>,
    taken: Taken,
}

impl Drop for Baggage {
    fn drop(&mut self) {
        assert!(!is_under_lock(), "чужой код зовут под замком");
        self.freed.fetch_add(1, Ordering::SeqCst);
        if !self.taken.is_so() {
            self.unborn.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Программа, которая берёт столько работ, сколько просят. Во входе: `count` — сколько, `after` — кто за кем стоит, `last` — каким видом заменить последнюю, `input` — как
/// зовут её вход.
#[derive(Default)]
struct Importer {
    freed: Arc<AtomicU32>,
    unborn: Arc<AtomicU32>,
    asked: AtomicU32,
}

impl Importer {
    fn order(&self, kind: &str) -> JobOrder {
        let taken = Taken::default();
        let baggage = Baggage {
            freed: Arc::clone(&self.freed),
            unborn: Arc::clone(&self.unborn),
            taken: taken.clone(),
        };
        JobOrder {
            errand: Some(Errand::telling(baggage, taken)),
            ..JobOrder::new(kind, Priority::Interactive)
        }
    }
}

impl Actions for Importer {
    fn list(&self) -> Vec<Capability> {
        [IMPORT, ONE]
            .map(|id| capability(id, CapabilityKind::Job, vec![Right::Export]))
            .into()
    }

    fn perform(&self, _: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if action == ONE {
            return Ok(Acted::Ordered(Box::new(self.order(ONE))));
        }
        let count = input["count"].as_u64().unwrap();
        let mut series = JobSeries::of((0..count).map(|_| self.order(IMPORT)));
        for (own, after) in input["after"].as_array().into_iter().flatten().enumerate() {
            series.jobs[own].after = serde_json::from_value(after.clone()).unwrap();
        }
        if let Some(name) = input["input"].as_str() {
            let last = &mut series.jobs.last_mut().unwrap().order;
            last.versions.insert(name.to_owned(), 7);
        }
        if let Some(kind) = input["last"].as_str() {
            series.jobs.last_mut().unwrap().order.kind = kind.to_owned();
        }
        series.answer.insert("folder".to_owned(), json!("films"));
        Ok(Acted::OrderedAll(Box::new(series)))
    }
}

struct Bench {
    desk: Desk,
    importer: Arc<Importer>,
}

impl Bench {
    fn new() -> Self {
        Self::with(|_| ())
    }

    fn with(change: impl FnOnce(&mut QueueLimits)) -> Self {
        let mut settings = settings();
        change(&mut settings.hub.jobs);
        let importer = Arc::<Importer>::default();
        let desk = Desk::with(film(), settings, importer.clone());
        Self { desk, importer }
    }

    fn takes(&self) -> JobRun {
        self.desk.host.start_next_job(&[IMPORT, ONE]).unwrap()
    }

    fn ends(&self, run: JobRun, outcome: Outcome) {
        let _ = self
            .desk
            .host
            .finish_job(run, outcome, &InputVersions::new());
    }

    fn freed(&self) -> u32 {
        self.importer.freed.load(Ordering::SeqCst)
    }
}

fn numbers(answer: &Value) -> Vec<JobId> {
    let jobs = answer["jobs"].as_array().unwrap().iter();
    jobs.map(|job| JobId(job.as_u64().unwrap())).collect()
}

fn state(client: &Client, job: JobId) -> JobState {
    client.session.job(client.link, job).unwrap().state
}

fn failed() -> Outcome {
    Outcome::Failed(Refusal::new(RefusalCode::Failed).because("file.broken"))
}

/// Ответ называет все работы подряд, а каждая живёт сама: одна сорвалась — остальные дойдут до конца. О каждой рассказывают события, и просьба у них одна.
#[test]
fn every_job_of_a_series_lives_its_own_life() {
    let bench = Bench::new();
    let ann = bench.desk.editor("ann");
    ann.listen(&[Topic::Jobs]);
    let answer = ann.act("five", IMPORT, json!({ "count": 5 })).unwrap();
    assert_eq!(answer["folder"], "films");
    assert_eq!(answer.get("job"), None);
    let jobs = numbers(&answer);
    assert_eq!(jobs.len(), 5);
    for (own, job) in jobs.iter().enumerate() {
        let run = bench.takes();
        assert_eq!(run.id(), *job, "берут по порядку");
        let outcome = if own == 2 {
            failed()
        } else {
            Outcome::Done(None)
        };
        bench.ends(run, outcome);
    }
    let states: Vec<_> = jobs.iter().map(|job| state(&ann, *job)).collect();
    assert!(matches!(states[2], JobState::Failed { .. }));
    let done = states
        .iter()
        .filter(|state| matches!(state, JobState::Done { .. }));
    assert_eq!(done.count(), 4);
    let mut told = Vec::new();
    for event in ann.hear().events {
        if let EventBody::Job { job } = &event.body {
            assert_eq!(event.operation, Some(operation("five")));
            assert_eq!(job.operation, Some(operation("five")));
            told.push(job.id);
        }
    }
    told.sort();
    told.dedup();
    assert_eq!(told, jobs);
}

/// Не взять хоть одну — не берут ни одной, и поручения освобождают вне замка.
#[test]
fn a_series_is_taken_whole_or_not_at_all() {
    let bench = Bench::with(|jobs| {
        jobs.waiting_per_connector = 1;
        jobs.jobs_in_series = 4;
    });
    let ann = bench.desk.editor("ann");
    bench
        .desk
        .host
        .turn_away_jobs(&["files.lost"], &Refusal::new(RefusalCode::Busy));
    let cases = [
        (
            json!({ "count": 3, "last": "files.lost" }),
            (RefusalCode::Busy, ""),
        ),
        (
            json!({ "count": 5 }),
            (RefusalCode::OutOfRange, reasons::JOB_SERIES_TOO_LONG),
        ),
        (
            json!({ "count": 3, "input": "project" }),
            (RefusalCode::Malformed, reasons::JOB_INPUT_RESERVED),
        ),
        (
            json!({ "count": 3, "after": [[], [2]] }),
            (RefusalCode::Malformed, reasons::JOB_WAITS_FOR_LATER),
        ),
        (
            json!({ "count": 3, "after": [[], [1]] }),
            (RefusalCode::Malformed, reasons::JOB_WAITS_FOR_LATER),
        ),
    ];
    let mut freed = 0;
    for (number, (input, (refused, reason))) in cases.into_iter().enumerate() {
        freed += u32::try_from(input["count"].as_u64().unwrap()).unwrap();
        let answer = ann.act(&format!("bad-{number}"), IMPORT, input);
        assert_eq!(code(answer), (refused, reason.to_owned()));
        assert!(ann.situation().jobs.is_empty(), "случай {number}");
        assert_eq!(bench.freed(), freed, "случай {number}");
    }
    let refused = ann.act("long", IMPORT, json!({ "count": 5 })).unwrap_err();
    assert_eq!(refused.details["most"], 4);

    // Место занято — полного заказа не берут тоже.
    ann.act("one", ONE, json!({})).unwrap();
    let full = ann.act("three", IMPORT, json!({ "count": 3 }));
    assert_eq!(code(full).1, reasons::JOB_QUEUE_FULL);
    assert_eq!(ann.situation().jobs.len(), 1);
}

/// Права и вопрос человеку — раньше первой работы. Программу без права даже не спрашивают.
#[test]
fn rights_are_settled_before_the_first_job() {
    let bench = Bench::new();
    let stranger = bench.desk.join("stranger", vec![allow(Right::ReadProject)]);
    let refused = stranger.act("no", IMPORT, json!({ "count": 3 }));
    assert_eq!(refused.unwrap_err().code, RefusalCode::Forbidden);
    let ask = vec![
        allow(Right::ReadProject),
        grant(Right::Export, Decision::Ask),
    ];
    let polite = bench.desk.join("polite", ask);
    let asked = polite.act("may", IMPORT, json!({ "count": 3 }));
    assert_eq!(asked.unwrap_err().code, RefusalCode::NeedsConfirmation);
    assert_eq!(bench.importer.asked.load(Ordering::SeqCst), 0);
    assert!(bench.desk.owner().situation().jobs.is_empty());
}

/// Ответ потерялся, и просьбу прислали снова: работы те же, вторых не заводят.
#[test]
fn a_repeated_series_is_the_same_series() {
    let bench = Bench::new();
    let ann = bench.desk.editor("ann");
    let first = ann.act("again", IMPORT, json!({ "count": 3 })).unwrap();
    bench.ends(bench.takes(), Outcome::Done(None));
    let second = ann.act("again", IMPORT, json!({ "count": 3 })).unwrap();
    assert_eq!(second, first);
    assert_eq!(ann.situation().jobs.len(), 3);
    assert_eq!(bench.importer.asked.load(Ordering::SeqCst), 1);
}

/// Цепочка: следующую не начинают, пока не вышла предыдущая. Сорвалась та или её остановили — следующая кончается сразу и называет, из-за кого.
#[test]
fn a_chain_ends_with_its_weak_link() {
    let chain = json!({ "count": 4, "after": [[], [0], [1], []] });
    for is_stopped in [false, true] {
        let bench = Bench::new();
        let ann = bench.desk.editor("ann");
        let jobs = numbers(&ann.act("chain", IMPORT, chain.clone()).unwrap());
        let job = ann.session.job(ann.link, jobs[1]).unwrap();
        assert_eq!(job.after, [jobs[0]], "клиент видит, кого она ждёт");
        let first = bench.takes();
        assert_eq!(first.id(), jobs[0]);
        let free = bench.takes();
        assert_eq!(free.id(), jobs[3], "вторая ждёт первой");
        assert!(bench.desk.host.start_next_job(&[IMPORT]).is_none());
        if is_stopped {
            let input = json!({ "job": jobs[0].0 });
            ann.act("stop", "job.cancel", input).unwrap();
            bench.ends(first, Outcome::Stopped);
        } else {
            bench.ends(first, failed());
        }
        for (own, because_of) in [(1, 0), (2, 1)] {
            let JobState::Failed { refusal } = state(&ann, jobs[own]) else {
                panic!("работа {own} так и ждёт");
            };
            let reason = refusal.reason.as_deref();
            assert_eq!(reason, Some(reasons::JOB_DEPENDENCY_FAILED));
            assert_eq!(refusal.details["job"], jobs[because_of].0);
        }
        bench.ends(free, Outcome::Done(None));
        assert!(matches!(state(&ann, jobs[3]), JobState::Done { .. }));
    }
}

/// Триста файлов одной просьбой. Очереди хватает на два заказа, памяти — на один: заказу этого довольно. Просьба, пришедшая следом, его не пережидает, а итоги
/// помнят, пока не кончатся все.
#[test]
fn three_hundred_files_take_one_place() {
    let bench = Bench::with(|jobs| {
        jobs.waiting_per_connector = 2;
        jobs.finished_kept = 1;
    });
    let ann = bench.desk.editor("ann");
    let jobs = numbers(&ann.act("many", IMPORT, json!({ "count": 300 })).unwrap());
    assert_eq!(jobs.len(), 300);
    bench.ends(bench.takes(), Outcome::Done(Some(json!("first"))));
    let urgent = ann.act("urgent", ONE, json!({})).unwrap();
    let full = ann.act("more", ONE, json!({}));
    assert_eq!(code(full).1, reasons::JOB_QUEUE_FULL);
    let next = bench.takes();
    assert_eq!(
        next.id().0,
        urgent["job"],
        "следующей просьбе ждать заказа незачем"
    );
    bench.ends(next, Outcome::Done(None));
    for _ in 1..300 {
        assert_eq!(
            state(&ann, jobs[0]),
            JobState::Done {
                result: Some(json!("first"))
            },
            "итог забыли, пока заказ идёт"
        );
        bench.ends(bench.takes(), Outcome::Done(None));
    }
    assert!(jobs.iter().all(|job| state(&ann, *job).is_over()));
    let last = ann.act("last", ONE, json!({})).unwrap();
    bench.ends(bench.takes(), Outcome::Done(None));
    let forgotten = ann.session.job(ann.link, jobs[299]);
    assert_eq!(code(forgotten).1, reasons::JOB_FORGOTTEN);
    let last = JobId(last["job"].as_u64().unwrap());
    assert!(state(&ann, last).is_over());
    // Триста, две одиночные и та, которой не нашлось места.
    assert_eq!(bench.freed(), 303);
}

/// Именем «project» ядро зовёт сам проект: и клиенту, и себе. Вход службы под ним никто бы не сверил, и устаревший результат лёг бы в монтаж. Отказывают такой работе, какой
/// бы дорогой её ни заказали, а клиент видит проект среди входов по-прежнему.
#[test]
fn the_name_of_the_project_is_not_for_an_input() {
    let bench = Bench::new();
    let host = &bench.desk.host;
    let named = |name: &str| {
        let mut order = JobOrder::new("films.count", Priority::Idle);
        order.versions.insert(name.to_owned(), 7);
        order
    };
    let refused = (RefusalCode::Malformed, reasons::JOB_INPUT_RESERVED.into());
    assert_eq!(code(host.order_job(named("project"))), refused);
    let turn = host.project_turn();
    let ahead = host.order_job_about(turn, named("project"), None);
    assert_eq!(code(ahead.map(|_| ())), refused);
    let job = host.order_job(named("film")).unwrap();
    let job = bench.desk.session.job(bench.desk.window, job).unwrap();
    assert!(turn.is_of(&job));
    let names: Vec<&str> = job.versions.keys().map(String::as_str).collect();
    assert_eq!(names, ["film", "project"]);
}

/// Просьба окна к службам: из неё вышло несколько работ.
fn placed(bench: &Bench, key: &str, input: Value, stop: &StopFlag) -> PlacedOrder {
    begun(bench, key, input, stop).place().unwrap()
}

/// То же, но её ещё составляют.
fn begun(bench: &Bench, key: &str, input: Value, stop: &StopFlag) -> Placing {
    let action = Action {
        operation: operation(key),
        seen: Some(EventNumber(0)),
        action: IMPORT.to_owned(),
        input,
    };
    let session = &bench.desk.session;
    let placing = session.begin_order(bench.desk.window, action, stop.clone());
    placing.unwrap()
}

/// Та же просьба ещё раз, теперь из окна: ответ у неё прежний, как и у чужой программы. Повторить её могли и тогда, когда первую ещё составляли.
#[test]
fn a_repeated_order_of_the_window_is_the_same_order() {
    let bench = Bench::new();
    let input = json!({ "count": 3 });
    let stop = StopFlag::default();
    let early = begun(&bench, "again", input.clone(), &stop);
    let first = placed(&bench, "again", input.clone(), &stop);
    assert_eq!(early.place().unwrap(), first);
    assert_eq!(placed(&bench, "again", input, &stop), first);
    assert_eq!(bench.importer.asked.load(Ordering::SeqCst), 1);
    // А другая просьба под тем же именем — ошибка, как и прежде.
    let session = &bench.desk.session;
    let other = Action {
        operation: operation("again"),
        seen: Some(EventNumber(0)),
        action: IMPORT.to_owned(),
        input: json!({ "count": 4 }),
    };
    let refused = session.begin_order(bench.desk.window, other, stop);
    let refused = code(refused.and_then(Placing::place));
    assert_eq!(refused.0, RefusalCode::OperationMismatch);
}

/// Ряд закрывают, или исполнителей не стало, а в очереди цепочка. Каждая работа в ней кончается этим же: отменена — отменена, а не «сорвалась соседка».
#[test]
fn a_chain_stopped_with_everybody_ends_like_everybody() {
    let chain = json!({ "count": 3, "after": [[], [0], [1]] });
    let lost = Refusal::new(RefusalCode::Unavailable).because(reasons::EXECUTORS_STUCK);
    for is_closing in [true, false] {
        let bench = Bench::new();
        let ann = bench.desk.editor("ann");
        let jobs = numbers(&ann.act("chain", IMPORT, chain.clone()).unwrap());
        let expected = if is_closing {
            bench.desk.host.close_jobs(&[IMPORT]);
            JobState::Cancelled
        } else {
            bench.desk.host.turn_away_jobs(&[IMPORT], &lost);
            JobState::Failed {
                refusal: lost.clone(),
            }
        };
        for job in jobs {
            assert_eq!(state(&ann, job), expected);
        }
    }
}

/// Программу закрывают, а в очереди двадцать тысяч работ, и каждая ждёт предыдущей. Кончаются они все разом, под одним замком, и остальные этого не замечают: перебирай
/// каждая всю очередь — вышло бы двести миллионов шагов.
#[test]
fn a_long_queue_is_closed_at_once() {
    const JOBS: usize = 20_000;
    let bench = Bench::with(|jobs| jobs.jobs_in_series = JOBS);
    let after: Vec<Vec<usize>> = (0..JOBS)
        .map(|own| own.checked_sub(1).into_iter().collect())
        .collect();
    let input = json!({ "count": JOBS, "after": after });
    placed(&bench, "many", input, &StopFlag::default());
    let began = Instant::now();
    bench.desk.host.close_jobs(&[IMPORT]);
    let took = began.elapsed();
    assert!(bench.desk.host.start_next_job(&[IMPORT]).is_none());
    assert_eq!(bench.freed(), u32::try_from(JOBS).unwrap());
    assert!(took < Duration::from_secs(2), "закрывали {took:?}");
}

/// Человек передумал обо всём заказе разом: и о том, который ещё составляют, и о начатом. Соседей, которые ждали, останавливают, а не винят в неудаче.
#[test]
fn a_series_is_recalled_whole() {
    let chain = json!({ "count": 3, "after": [[], [0], [1]] });
    for is_early in [true, false] {
        let bench = Bench::new();
        let (session, window) = (&bench.desk.session, bench.desk.window);
        let stop = StopFlag::default();
        if is_early {
            session.recall_order(window, &stop).unwrap();
        }
        let placed = placed(&bench, "window", chain.clone(), &stop);
        let PlacedOrder::Series { first, count: 3 } = placed else {
            panic!("ждали трёх работ: {placed:?}");
        };
        if !is_early {
            let run = bench.takes();
            session.recall_order(window, &stop).unwrap();
            let look = session.look_at_series(window, first, 3).unwrap();
            assert_eq!((look.over, look.state), (2, JobState::Stopping));
            bench.ends(run, Outcome::Stopped);
        }
        for number in first.0..first.0 + 3 {
            let job = session.job(window, JobId(number)).unwrap();
            assert_eq!(job.state, JobState::Cancelled);
        }
        assert!(bench.desk.host.start_next_job(&[IMPORT]).is_none());
        assert_eq!(bench.freed(), 3);
    }
}

/// Заказ целиком: сколько из него готово и какая это доля. Чужому клиенту о нём не говорят ничего нового.
#[test]
fn a_series_is_seen_as_one_piece_of_work() {
    let bench = Bench::new();
    let (session, window) = (&bench.desk.session, bench.desk.window);
    let placed = placed(
        &bench,
        "window",
        json!({ "count": 4 }),
        &StopFlag::default(),
    );
    let PlacedOrder::Series { first, .. } = placed else {
        panic!("ждали нескольких работ: {placed:?}");
    };
    let look = || session.look_at_series(window, first, 4).unwrap();
    assert_eq!(look().state, JobState::Queued { ahead: None });
    bench.ends(bench.takes(), failed());
    let going = |progress: f32| JobState::Running {
        progress: Some(progress),
    };
    assert_eq!((look().over, look().state), (1, going(0.25)));
    let run = bench.takes();
    let half = Report {
        progress: Some(0.5),
        memory_bytes: 0,
    };
    bench.desk.host.report_job(&run, half);
    assert_eq!((look().over, look().state), (1, going(0.375)));
    bench.ends(run, Outcome::Done(None));
    for _ in 0..2 {
        bench.ends(bench.takes(), Outcome::Done(None));
    }
    assert_eq!((look().over, look().all), (4, 4));
    assert_eq!(look().state, JobState::Done { result: None });
}

/// Просили о пустом списке: работ нет, и это не ошибка.
#[test]
fn an_empty_series_is_over_at_once() {
    let bench = Bench::new();
    let ann = bench.desk.editor("ann");
    let answer = ann.act("none", IMPORT, json!({ "count": 0 })).unwrap();
    assert!(numbers(&answer).is_empty());
    assert!(ann.situation().jobs.is_empty());
}

/// Исполнитель видит и то, до чего очередь ещё не дошла: чьё оно, из какой просьбы и под каким номером. Чужие виды и кончившееся сюда не попадают.
#[test]
fn an_executor_sees_the_jobs_that_still_wait() {
    let bench = Bench::new();
    let (ann, bob) = (bench.desk.editor("ann"), bench.desk.editor("bob"));
    let hers = numbers(&ann.act("three", IMPORT, json!({ "count": 3 })).unwrap());
    let his = numbers(&bob.act("two", IMPORT, json!({ "count": 2 })).unwrap());
    ann.act("other", ONE, json!({})).unwrap();
    bench.ends(bench.takes(), Outcome::Done(None));
    let run = bench.takes();
    let seen = bench.desk.host.unfinished_jobs(&[IMPORT]);
    let ids: Vec<JobId> = seen.iter().map(|job| job.id).collect();
    let wanted: Vec<JobId> = hers[1..].iter().chain(&his).copied().collect();
    assert_eq!(ids, wanted);
    for job in &seen {
        let (owner, key) = if hers.contains(&job.id) {
            (ann.link.client(), "three")
        } else {
            (bob.link.client(), "two")
        };
        assert_eq!(job.owner, Some(owner));
        assert_eq!(job.operation, Some(operation(key)));
        let is_taken = job.id == run.id();
        assert_eq!(
            is_taken,
            matches!(job.state, JobState::Running { .. }),
            "{job:?}"
        );
    }
    assert!(bench.desk.host.unfinished_jobs(&["files.lost"]).is_empty());
    bench.ends(run, Outcome::Stopped);
}

/// Работу, которая ещё ждёт, отозвали. Место в очереди свободно сразу: ни идущей, ни своей очереди для этого не ждут.
#[test]
fn a_waiting_job_gives_its_place_back_at_once() {
    let bench = Bench::with(|jobs| jobs.waiting_per_connector = 1);
    let ann = bench.desk.editor("ann");
    ann.act("going", ONE, json!({})).unwrap();
    let going = bench.takes();
    ann.act("waiting", ONE, json!({})).unwrap();
    let full = ann.act("late", ONE, json!({}));
    assert_eq!(code(full).1, reasons::JOB_QUEUE_FULL);
    let waiting = bench.desk.host.unfinished_jobs(&[ONE]);
    let waiting = waiting.iter().find(|job| job.id != going.id()).unwrap();
    ann.session.cancel_job(ann.link, waiting.id).unwrap();
    assert_eq!(bench.desk.host.unfinished_jobs(&[ONE]).len(), 1);
    ann.act("now", ONE, json!({})).unwrap();
    bench.ends(going, Outcome::Done(None));
}

/// Поручение пропадает и когда заказ не приняли, и когда принятую работу отменили до начала. Хозяин поручения отличает одно от другого: отменённое можно предложить повторить.
#[test]
fn an_errand_knows_whether_its_job_was_ever_born() {
    let bench = Bench::new();
    let rights = vec![allow(Right::ReadProject), allow(Right::Export)];
    let ann = bench.desk.join("ann", rights);
    let answer = ann.act("one", IMPORT, json!({ "count": 2 })).unwrap();
    for job in numbers(&answer) {
        ann.session.cancel_job(ann.link, job).unwrap();
    }
    let unborn = || bench.importer.unborn.load(Ordering::SeqCst);
    assert_eq!((bench.freed(), unborn()), (2, 0));
    // Имя входа занято ядром: такой заказ не принимают целиком.
    let refused = json!({ "count": 2, "input": "project" });
    ann.act("two", IMPORT, refused).unwrap_err();
    assert_eq!((bench.freed(), unborn()), (4, 2));
}
