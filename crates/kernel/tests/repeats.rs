//! Память об ответах: повтор, чужое содержимое под тем же ключом и честное «не помню».
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::time::Duration;

fn request(text: Value) -> Fingerprint {
    let request: Request = serde_json::from_value(text).unwrap();
    Fingerprint::of(&request).unwrap()
}

fn export(id: &str, input: Value) -> Operation {
    let request = request(json!({
        "do": "act", "operation": id, "action": "export.start", "input": input
    }));
    Operation {
        project: ProjectId::new("film").unwrap(),
        id: operation(id),
        fingerprint: request,
    }
}

fn need() -> Need {
    Need::new(Right::Export)
}

fn client(hub: &mut Hub, name: &str) -> Link {
    join_guest(hub, name, vec![allow(Right::Export)], at(0))
}

#[test]
fn the_same_request_gets_the_same_answer() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let first = export("key", json!({"path": "/a.mp4", "size": [1920, 1080]}));
    assert_eq!(hub.recall(link, &need(), &first, at(0)), Ok(Recall::New));
    let reply = Reply::Done(json!({"job": 7}));
    hub.remember(link, &first, reply.clone(), at(0));
    // Те же поля в другом порядке — та же просьба.
    let same = export("key", json!({"size": [1920, 1080], "path": "/a.mp4"}));
    let repeated = hub.recall(link, &need(), &same, at(1)).unwrap();
    assert_eq!(repeated, Recall::Repeated(reply));

    let other = export("key", json!({"path": "/b.mp4", "size": [1920, 1080]}));
    let changed = (
        RefusalCode::OperationMismatch,
        reasons::OPERATION_CHANGED.to_owned(),
    );
    assert_eq!(code(hub.recall(link, &need(), &other, at(1))), changed);
    // Ключ принадлежит клиенту и проекту.
    let neighbour = client(&mut hub, "two");
    let answer = hub.recall(neighbour, &need(), &other, at(1));
    assert_eq!(answer, Ok(Recall::New));
    let elsewhere = Operation {
        project: ProjectId::new("other film").unwrap(),
        ..other
    };
    let answer = hub.recall(link, &need(), &elsewhere, at(1));
    assert_eq!(answer, Ok(Recall::New));
}

/// Повтор после «подожди» должен исполниться, а не получить «подожди» навсегда.
#[test]
fn only_final_answers_are_remembered() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let wait = export("wait", json!({}));
    let busy = Reply::Refused(Box::new(Refusal::new(RefusalCode::NotReady)));
    hub.remember(link, &wait, busy, at(0));
    assert_eq!(hub.recall(link, &need(), &wait, at(0)), Ok(Recall::New));
    let wrong = export("wrong", json!({}));
    let refused = Reply::Refused(Box::new(Refusal::new(RefusalCode::OutOfRange)));
    hub.remember(link, &wrong, refused.clone(), at(0));
    let answer = hub.recall(link, &need(), &wrong, at(0));
    assert_eq!(answer, Ok(Recall::Repeated(refused)));
}

/// Ответ вытеснен. Ядро не притворяется, что операции не было: её применили бы второй раз.
#[test]
fn a_forgotten_answer_is_an_unknown_outcome() {
    let mut few = limits();
    few.operations = OperationLimits {
        answers: 2,
        kept_for: Duration::from_secs(100),
        forgotten: 3,
    };
    let mut hub = hub_with(few);
    let link = client(&mut hub, "one");
    let keys: Vec<Operation> = (0..6)
        .map(|index| export(&format!("key-{index}"), json!({})))
        .collect();
    let unknown = (
        RefusalCode::OutcomeUnknown,
        reasons::OPERATION_FORGOTTEN.to_owned(),
    );
    let remember = |hub: &mut Hub, index: usize, now| {
        assert_eq!(
            hub.recall(link, &need(), &keys[index], now),
            Ok(Recall::New)
        );
        let reply = Reply::Done(json!(index));
        hub.remember(link, &keys[index], reply, now);
    };
    for index in 0..3 {
        remember(&mut hub, index, at(index as u64));
    }
    assert_eq!(code(hub.recall(link, &need(), &keys[0], at(3))), unknown);
    let kept = hub.recall(link, &need(), &keys[1], at(3));
    assert_eq!(kept, Ok(Recall::Repeated(Reply::Done(json!(1)))));
    // Ответу, который помещается, выходит срок.
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(101)));
    assert_eq!(code(hub.recall(link, &need(), &keys[1], at(101))), unknown);
    assert!(hub.recall(link, &need(), &keys[2], at(101)).is_ok());
    // Новой операции память о старых не мешает.
    remember(&mut hub, 3, at(101));
    assert!(hub.recall(link, &need(), &keys[3], at(101)).is_ok());
}

/// Ответ о правке тысяч клипов тяжёл. Он вытесняет старые, но сам остаётся: его повтор вероятнее всего.
#[test]
fn a_huge_answer_makes_room_for_itself() {
    let mut few = limits();
    few.operations.answers = 5;
    let mut hub = hub_with(few);
    let link = client(&mut hub, "one");
    let keys = ["small", "huge", "next"].map(|id| export(id, json!({})));
    let done = Reply::Done(json!(null));
    hub.remember(link, &keys[0], done.clone(), at(0));
    let clip = |id| Touched {
        object: ObjectId {
            kind: ObjectKind::Clip,
            id,
        },
        change: Change::Changed,
        properties: Vec::new(),
    };
    let receipt = Receipt {
        operation: operation("huge"),
        revision: Revision(2),
        mode: EditMode::Apply,
        created: Vec::new(),
        touched: (0..1000).map(clip).collect(),
        consequences: Vec::new(),
        repeated: false,
        gesture: None,
    };
    hub.remember(link, &keys[1], Reply::Receipt(Box::new(receipt)), at(0));
    let unknown = RefusalCode::OutcomeUnknown;
    assert_eq!(code(hub.recall(link, &need(), &keys[0], at(0))).0, unknown);
    let repeated = hub.recall(link, &need(), &keys[1], at(0)).unwrap();
    let Recall::Repeated(Reply::Receipt(receipt)) = repeated else {
        panic!("квитанция на месте");
    };
    assert!(receipt.repeated);
    assert_eq!(receipt.touched.len(), 1000);
    hub.remember(link, &keys[2], done, at(0));
    assert_eq!(code(hub.recall(link, &need(), &keys[1], at(0))).0, unknown);
    assert!(hub.recall(link, &need(), &keys[2], at(0)).is_ok());
}

/// Право забрали. Прежний ответ — тоже выдача, и её больше нет.
#[test]
fn a_repeat_does_not_go_around_a_revoked_right() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = client(&mut hub, "one");
    let done = export("key", json!({}));
    let reply = Reply::Done(json!({"path": "/films/a.mp4"}));
    hub.remember(link, &done, reply, at(0));
    hub.set_rights(owner, &connector("one"), Rights::default(), at(1))
        .unwrap();
    let refusal = code(hub.recall(link, &need(), &done, at(1)));
    let not_granted = reasons::NOT_GRANTED.to_owned();
    assert_eq!(refusal, (RefusalCode::Forbidden, not_granted));
}

/// Правка внутри программы идёт без перевода в текст, но отличается так же надёжно.
#[test]
fn typed_requests_are_told_apart_too() {
    let same = Fingerprint::of_typed(&("cut", 7, 120));
    assert_eq!(same, Fingerprint::of_typed(&("cut", 7, 120)));
    assert_ne!(same, Fingerprint::of_typed(&("cut", 7, 121)));
}
