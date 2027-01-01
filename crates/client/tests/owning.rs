//! Власть владельца над чужой программой: согласие, отзыв прав, аренды и работы.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{Client, Dial, Line, OwnerDecides, Settings, Web, line::Incoming, protocol::*};
use common::*;
use kernel::{
    Acted, Actions, Answer, Asked, JobOrder, Offer, Outcome, Prepared, Report, Resources, Supply,
    Wanted,
};
use serde_json::json;
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

/// Программа, которая умеет заказать работу и отдать картинку.
struct Program {
    /// Сколько картинок сейчас отдано.
    lent: Arc<AtomicUsize>,
}

struct Picture(Arc<AtomicUsize>);

impl Drop for Picture {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Resources for Program {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let revision = wanted.frozen.revision;
        Ok(Prepared::new(0, move |_| self.make(revision)))
    }
}

impl Program {
    fn make(&self, revision: Revision) -> Result<Supply, Refusal> {
        self.lent.fetch_add(1, Ordering::SeqCst);
        Ok(Supply {
            offer: Offer {
                variant: VariantId(1),
                revision,
                shape: ResourceShape::Buffer {
                    bytes: 1024,
                    stride: 4,
                    meaning: "test".to_owned(),
                },
                delivery: Delivery::Encoded,
                cost: CopyCost::default(),
                is_draft: false,
                inputs: String::new(),
                lacking: Vec::new(),
                keep_for: PATIENCE,
            },
            resource: Arc::new(Picture(Arc::clone(&self.lent))),
        })
    }
}

struct Orders;

impl Actions for Orders {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: "test.count".to_owned(),
            kind: CapabilityKind::Job,
            summary: "Считает.".to_owned(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "object" }),
            rights: vec![Right::Export],
            rights_by_input: Vec::new(),
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            can_cancel: true,
            refusals: Vec::new(),
        }]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        Ok(Acted::Ordered(Box::new(JobOrder::new(
            "test.count",
            Priority::Interactive,
        ))))
    }
}

/// Правит только с согласия. Библиотека сама ждёт ответа и повторяет: снаружи это один вызов.
#[test]
fn an_edit_waits_for_the_owners_consent() {
    let mut bench = Bench::new();
    let mut grants = allow(&TO_EDIT[..2]);
    grants.push(grant(Right::EditDirectly, Decision::Ask));
    bench.connector("helper", grants);
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let before = bench.markers();
    let decide = |answer: Answer| {
        let asked = || bench.session.questions(bench.window).unwrap();
        bench.wait("вопрос владельцу", || !asked().is_empty());
        let question = asked().remove(0);
        assert_eq!(question.client, helper.id());
        bench
            .session
            .answer(bench.window, question.id, answer)
            .unwrap();
    };
    std::thread::scope(|scope| {
        let marking = scope.spawn(|| mark(&helper, "1s"));
        decide(Answer::Once);
        marking.join().unwrap().unwrap();
        assert_eq!(bench.markers(), before + 1);
        let marking = scope.spawn(|| mark(&helper, "2s"));
        decide(Answer::No);
        let refused = marking.join().unwrap().unwrap_err();
        assert_eq!(refused.reason(), Some("right.owner_said_no"));
        assert_eq!(bench.markers(), before + 1);
    });

    let impatient = Settings {
        owner_decides: OwnerDecides::TellMe,
        ..settings("helper")
    };
    let dial = Web::at(web.address());
    let other = Client::connect(dial, entrance("helper"), impatient).unwrap();
    let refused = mark(&other, "3s").unwrap_err();
    assert_eq!(
        refused.refusal().unwrap().code,
        RefusalCode::NeedsConfirmation
    );
}

/// Отозвали — связь рвётся сразу: ни событий, ни аренд, ни возвращения. Соседа это не касается.
#[test]
fn revoked_rights_cut_the_subscription_and_the_leases_at_once() {
    let lent = Arc::new(AtomicUsize::new(0));
    let mut bench = Bench::with(Setting {
        resources: Arc::new(Program {
            lent: Arc::clone(&lent),
        }),
        ..Setting::default()
    });
    let rights = [&TO_EDIT[..], &[Right::ReadFrames]].concat();
    bench.connector("helper", allow(&rights));
    bench.connector("other", allow(&rights));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let other = come_by_web(&web, "other").unwrap();
    helper.subscribe(&[Topic::Document]).unwrap();
    let picture = helper.lease("frame", json!({}), place()).unwrap();
    let others = other.lease("frame", json!({}), place()).unwrap();
    assert_eq!(picture.delivery, Delivery::Encoded);
    assert_eq!(lent.load(Ordering::SeqCst), 2);

    bench.revoke("helper");
    bench.owner_marks(1.0);
    let gone = loop {
        match helper.next_news(PATIENCE) {
            Ok(Some(client::News::Event(event))) => {
                panic!("после отзыва рассказали о проекте: {event:?}")
            }
            Ok(_) => {}
            Err(gone) => break gone,
        }
    };
    assert_eq!(gone.reason(), Some("connection.not_admitted"));
    bench.wait("картинка вернулась", || {
        lent.load(Ordering::SeqCst) == 1
    });
    let turned = bench.door.turned_away();
    assert!(
        turned
            .iter()
            .any(|one| one.why == channel::Why::NotAdmitted)
    );

    mark(&other, "2s").unwrap();
    assert_eq!(other.situation().unwrap().leases.len(), 1);
    drop(others);
    bench.wait("и соседняя тоже", || {
        lent.load(Ordering::SeqCst) == 0
    });
    drop(picture);
}

/// За одной работой следят двое, и заканчивается она для обоих. Один отчёт достаётся каждому, а не тому, кто успел раньше.
#[test]
fn two_wait_for_the_same_job_and_both_hear_its_end() {
    let mut bench = Bench::with(Setting {
        actions: Arc::new(Orders),
        ..Setting::default()
    });
    bench.connector("helper", allow(&[Right::ReadProject, Right::Export]));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let output = helper.act("test.count", json!({})).unwrap();
    let job = JobId(output["job"].as_u64().unwrap());
    // Оба ждут в своих потоках и рассказывают сюда всё, что услышали: зависший проверку не вешает.
    let (says, heard) = mpsc::channel();
    for who in 0..2 {
        let (helper, says) = (helper.clone(), says.clone());
        std::thread::spawn(move || {
            let done = helper.wait_for_job(job, |job| {
                says.send((who, job.state.clone())).unwrap();
            });
            done.unwrap();
        });
    }
    let both_hear = |is_it: fn(&JobState) -> bool| {
        let mut waiting = vec![0, 1];
        while !waiting.is_empty() {
            let (who, told) = heard.recv_timeout(Duration::from_secs(10)).unwrap();
            if is_it(&told) {
                waiting.retain(|one| *one != who);
            }
        }
    };
    both_hear(|state| matches!(state, JobState::Queued { .. }));
    let run = bench.host.start_next_job(&["test.count"]).unwrap();
    both_hear(|state| matches!(state, JobState::Running { .. }));
    let settled = bench
        .host
        .finish_job(run, Outcome::Done(None), &InputVersions::new());
    assert_eq!(settled, kernel::Settled::Accepted);
    both_hear(|state| matches!(state, JobState::Done { .. }));
}

/// Связь, на которой вести о работах пропадают.
struct DeafToJobs(Box<dyn Incoming>);

impl Incoming for DeafToJobs {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        loop {
            let message = self.0.receive()?;
            let is_about_a_job = matches!(
                &message,
                Some(ServerMessage::Event(event)) if matches!(event.body, EventBody::Job { .. })
            );
            if !is_about_a_job {
                return Ok(message);
            }
        }
    }
}

/// Весть о конце работы не дошла, и разрыва об этом не было. Ждущий спрашивает о работе сам и дожидается её конца.
#[test]
fn a_job_whose_news_never_arrives_is_still_waited_to_its_end() {
    let mut bench = Bench::with(Setting {
        actions: Arc::new(Orders),
        ..Setting::default()
    });
    bench.connector("helper", allow(&[Right::ReadProject, Right::Export]));
    let web = bench.open_web();
    let address = web.address();
    let dial = move || {
        let line = Web::at(address).dial()?;
        Ok(Line {
            incoming: Box::new(DeafToJobs(line.incoming)),
            ..line
        })
    };
    let asks_again_soon = Settings {
        answer_within: Duration::from_secs(2),
        ..settings("helper")
    };
    let helper = Client::connect(dial, entrance("helper"), asks_again_soon).unwrap();
    let output = helper.act("test.count", json!({})).unwrap();
    let job = JobId(output["job"].as_u64().unwrap());

    let (says, heard) = mpsc::channel();
    let waiting = helper.clone();
    std::thread::spawn(move || {
        let done = waiting.wait_for_job(job, |job| {
            let _ = says.send(job.state.clone());
        });
        done.map(drop)
    });
    let first = heard.recv_timeout(PATIENCE).unwrap();
    assert!(matches!(first, JobState::Queued { .. }), "{first:?}");
    let run = bench.host.start_next_job(&["test.count"]).unwrap();
    let settled = bench
        .host
        .finish_job(run, Outcome::Done(None), &InputVersions::new());
    assert_eq!(settled, kernel::Settled::Accepted);

    loop {
        let told = heard.recv_timeout(PATIENCE);
        if matches!(
            told.expect("конца так и не дождались"),
            JobState::Done { .. }
        ) {
            break;
        }
    }
}

/// Работу заказали, следят за её ходом и отменяют.
#[test]
fn a_long_job_is_followed_to_its_end() {
    let mut bench = Bench::with(Setting {
        actions: Arc::new(Orders),
        ..Setting::default()
    });
    bench.connector("helper", allow(&[Right::ReadProject, Right::Export]));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let order = || {
        let output = helper.act("test.count", json!({})).unwrap();
        JobId(output["job"].as_u64().unwrap())
    };
    let first = order();
    let host = bench.host.clone();
    let mut shares = Vec::new();
    let done = std::thread::scope(|scope| {
        scope.spawn(|| {
            let run = host.start_next_job(&["test.count"]).unwrap();
            for share in [0.25, 0.75] {
                let report = Report {
                    progress: Some(share),
                    memory_bytes: 0,
                };
                host.report_job(&run, report);
                std::thread::sleep(Duration::from_millis(20));
            }
            let outcome = Outcome::Done(Some(json!(42)));
            let settled = host.finish_job(run, outcome, &InputVersions::new());
            assert_eq!(settled, kernel::Settled::Accepted);
        });
        helper.wait_for_job(first, |job| shares.push(job.state.clone()))
    });
    let expected = JobState::Done {
        result: Some(json!(42)),
    };
    assert_eq!(done.unwrap().state, expected);
    assert_eq!(shares.last(), Some(&expected));

    let second = order();
    helper.cancel_job(second).unwrap();
    let cancelled = helper.wait_for_job(second, |_| {}).unwrap();
    assert_eq!(cancelled.state, JobState::Cancelled);
    let unknown = helper.wait_for_job(JobId(999), |_| {}).unwrap_err();
    assert_eq!(unknown.reason(), Some("job.forgotten"));
}
