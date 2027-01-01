//! Ответ потерялся, и клиент прислал ту же просьбу ещё раз. Второй раз она не применяется, какой бы ни была.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    desk::{Client, Desk, MAIN, clips, fade, mark, package},
    operation,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// Программа с одним действием, которое считает, сколько раз его позвали.
#[derive(Default)]
struct Counter(AtomicU64);

impl Actions for Counter {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: "count.up".to_owned(),
            kind: CapabilityKind::Action,
            summary: "Считает.".to_owned(),
            input: json!({}),
            output: json!({}),
            rights: vec![Right::Export],
            rights_by_input: Vec::new(),
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            can_cancel: false,
            refusals: Vec::new(),
        }]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        let count = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Acted::Done(json!(count)))
    }
}

/// Кадры, которых всегда хватает.
struct Frames;

impl Resources for Frames {
    fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        Ok(Prepared::new(16, |_| {
            Ok(Supply {
                offer: common::picture(16, common::desk::moment(5)),
                resource: Arc::new(vec![0_u8; 16]),
            })
        }))
    }
}

/// Просьбы всех видов, по порядку: каждая следующая стоит на прошлой.
fn requests(clips: &[String], start: Revision) -> Vec<Request> {
    let next = |after: u64| Revision(start.0 + after);
    let place = || Place::root(MAIN);
    let read = Read {
        query: "project.get".to_owned(),
        input: json!({}),
        place: place(),
        state: DocumentState::Confirmed,
        at: None,
        page: None,
    };
    let ask = Ask {
        place: place(),
        operations: vec!["clip.delete".to_owned()],
        objects: vec![clips[0].parse().unwrap()],
        at: None,
    };
    let gesture = GestureId(1);
    vec![
        Request::Capabilities,
        Request::Subscribe(Subscribe {
            topics: vec![Topic::Document],
            after: None,
        }),
        Request::Availability(ask),
        Request::Situation,
        Request::Read(read),
        Request::Edit(package("mark", start, vec![mark(0.25)])),
        Request::Edit(package("fade", next(1), vec![fade(&clips[0], 40.0)])),
        Request::Undo {
            operation: operation("undo"),
            variant: MAIN,
            expected: next(2),
        },
        Request::Redo {
            operation: operation("redo"),
            variant: MAIN,
            expected: next(3),
        },
        Request::Gesture(GestureStep::Begin {
            gesture,
            expected: next(4),
            place: place(),
        }),
        Request::Gesture(GestureStep::Show {
            gesture,
            number: 1,
            commands: vec![mark(0.75)],
        }),
        Request::Gesture(GestureStep::Commit {
            gesture,
            number: 1,
            operation: operation("commit"),
        }),
        Request::Gesture(GestureStep::Cancel { gesture }),
        Request::Act(Action {
            operation: operation("count"),
            seen: Some(EventNumber(0)),
            action: "count.up".to_owned(),
            input: Value::Null,
        }),
        Request::Acquire {
            resource: "frame".to_owned(),
            input: Value::Null,
            place: place(),
        },
        Request::Release {
            resource: ResourceId(1),
        },
        Request::Unsubscribe,
    ]
}

/// Каждую просьбу шлют дважды подряд, а каждую с ключом — ещё и в самом конце, когда документ давно ушёл вперёд, и после
/// обрыва. Документ, история и счётчик действий ровно такие, как от одного раза.
#[test]
fn nothing_is_done_twice() {
    let run = |times: usize| {
        let counter = Arc::new(Counter::default());
        let desk = Desk::on(common::desk::film(), common::desk::settings(), |ports| {
            Ports {
                actions: counter.clone(),
                resources: Arc::new(Frames),
                ..ports
            }
        });
        let mut ann = desk.editor("ann");
        let clips = clips(&desk.document());
        let requests = requests(&clips, desk.revision());
        let mut keyed: Vec<(Request, ServerMessage)> = Vec::new();
        for request in &requests {
            let first = ann.ask(request.clone());
            for _ in 1..times {
                let again = ann.ask(request.clone());
                assert_eq!(kind(&again), kind(&first), "{request:?}: {again:?}");
                if let ServerMessage::Receipt { receipt, .. } = &again {
                    assert!(receipt.repeated, "{request:?}");
                }
            }
            if has_key(request) {
                keyed.push((request.clone(), first));
            }
        }
        if times > 1 {
            ann = break_and_return(&desk, &ann);
            for (request, first) in &keyed {
                let late = ann.ask(request.clone());
                assert_eq!(told(&late), told(first), "{request:?}");
            }
        }
        (
            desk.document(),
            desk.revision(),
            counter.0.load(Ordering::SeqCst),
            ann.situation().can_undo,
        )
    };
    let once = run(1);
    assert_eq!(once.2, 1);
    assert_eq!(run(3), once);
}

fn has_key(request: &Request) -> bool {
    matches!(
        request,
        Request::Edit(_)
            | Request::Undo { .. }
            | Request::Redo { .. }
            | Request::Act(_)
            | Request::Gesture(GestureStep::Commit { .. })
    )
}

fn kind(answer: &ServerMessage) -> &'static str {
    match answer {
        // Второго такого же нет: первый раз уже всё закончил.
        ServerMessage::Refused { refusal, .. } if refusal.code == RefusalCode::NotFound => "over",
        ServerMessage::Done { output, .. } if output.is_null() => "over",
        ServerMessage::Refused { .. } => "refused",
        ServerMessage::Done { .. } => "done",
        ServerMessage::Receipt { .. } => "receipt",
        ServerMessage::Preview { .. } => "preview",
        ServerMessage::Page { .. } => "page",
        ServerMessage::Lease { .. } => "lease",
        ServerMessage::Situation { .. } => "situation",
        ServerMessage::Subscribed { .. } => "subscribed",
        ServerMessage::Capabilities { .. } => "capabilities",
        ServerMessage::Availability { .. } => "availability",
        other => panic!("такого ответа не ждали: {other:?}"),
    }
}

/// Ответ без отметки о повторе: в остальном он обязан быть тем же.
fn told(answer: &ServerMessage) -> ServerMessage {
    let mut answer = answer.clone();
    if let ServerMessage::Receipt { receipt, .. } = &mut answer {
        receipt.repeated = false;
    }
    answer
}

fn break_and_return(desk: &Desk, client: &Client) -> Client {
    desk.session.disconnect(client.link);
    let arrival = common::arrival("ann", common::guest("ann"));
    let session = SessionId::new("run-1").unwrap();
    let joined = desk
        .session
        .connect(common::comes_back(arrival, &session, client.id()))
        .unwrap();
    assert_eq!(joined.welcomed, Welcomed::Back);
    Client::new(desk.session.clone(), joined.link)
}

/// Опоздавшая просьба об отмене, ответ на которую ядро уже забыло, следующей правки не снимает.
#[test]
fn a_late_undo_never_takes_the_next_edit() {
    let mut settings = common::desk::settings();
    settings.hub.operations.answers = 1;
    settings.hub.operations.forgotten = 1;
    let desk = Desk::with(common::desk::film(), settings, Arc::new(NothingHere));
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    let seen = ann
        .send("two", vec![fade(&clips[1], 50.0)])
        .unwrap()
        .revision;
    ann.undo("undo", seen).unwrap();
    for step in 0..4 {
        ann.send(
            &format!("more-{step}"),
            vec![mark(0.1 * f64::from(step + 1))],
        )
        .unwrap();
    }
    let document = desk.document();
    let late = ann.undo("undo", seen).unwrap_err();
    assert_eq!(late.code, RefusalCode::OutcomeUnknown);
    // И под новым ключом по старой версии отмены нет: клиент просит снять не то, что снялось бы.
    let stale = ann.undo("another undo", seen).unwrap_err();
    assert_eq!(stale.code, RefusalCode::OutcomeUnknown);
    assert_eq!(desk.document(), document);
}

/// Две одинаковые просьбы пришли одновременно разными путями. Обе прошли проверку повтора раньше, чем хоть одна вышла.
#[test]
fn the_same_edit_in_flight_twice_is_applied_once() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let start = desk.revision();
    let edit = package("mark", start, vec![mark(0.5)]);
    std::thread::scope(|threads| {
        let (clock, slow, same) = (desk.clock.clone(), ann.clone(), edit.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            slow.edit(same)
        });
        let stopped = desk.clock.wait_until_stopped();
        let first = ann.edit(edit).unwrap();
        drop(stopped);
        let second = running.join().unwrap().unwrap();
        assert!(!first.repeated && second.repeated);
        assert_eq!(first.revision, second.revision);
    });
    assert_eq!(desk.revision(), Revision(start.0 + 1));
}

/// Под тем же ключом пришло другое. Ни то ни другое не применяется вслепую.
#[test]
fn another_request_under_the_same_key_is_refused() {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let start = desk.revision();
    ann.edit(package("key", start, vec![mark(0.5)])).unwrap();
    let other = ann
        .edit(package("key", start, vec![mark(0.7)]))
        .unwrap_err();
    assert_eq!(other.code, RefusalCode::OperationMismatch);
    let undo = ann.undo("key", start).unwrap_err();
    assert_eq!(undo.code, RefusalCode::OperationMismatch);
    assert_eq!(desk.revision(), Revision(start.0 + 1));
}
