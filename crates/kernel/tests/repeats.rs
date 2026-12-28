//! Память об ответах: повтор, чужое содержимое под тем же ключом и честное «не помню».
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{sync::Arc, time::Duration};

fn request(text: Value) -> Fingerprint {
    let request: Request = serde_json::from_value(text).unwrap();
    Fingerprint::of(&request).unwrap()
}

fn export(id: &str, input: Value) -> Operation {
    let request = request(json!({
        "do": "act", "operation": id, "seen": 0, "action": "export.start", "input": input
    }));
    Operation {
        project: ProjectId::new("film").unwrap(),
        id: operation(id),
        fingerprint: request,
        based_on: BasedOn::Nothing,
    }
}

fn need() -> Need {
    Need::new(Right::Export)
}

fn done(output: Value) -> Reply {
    Reply::Done(Arc::new(output))
}

/// Ответ, каким его запоминают: отдадут его, только пока у клиента есть право на само действие.
fn kept(output: Value) -> Kept {
    Kept::done(Arc::new(output)).on(vec![need()])
}

fn client(hub: &mut Hub, name: &str) -> Link {
    join_guest(hub, name, vec![allow(Right::Export)], at(0))
}

#[test]
fn the_same_request_gets_the_same_answer() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let first = export("key", json!({"path": "/a.mp4", "size": [1920, 1080]}));
    assert_eq!(hub.recall(link, &first, at(0)), Ok(Recall::New));
    hub.remember(link, &first, kept(json!({"job": 7})), at(0));
    // Те же поля в другом порядке — та же просьба.
    let same = export("key", json!({"size": [1920, 1080], "path": "/a.mp4"}));
    let repeated = hub.recall(link, &same, at(1)).unwrap();
    assert_eq!(repeated, Recall::Repeated(done(json!({"job": 7}))));

    let other = export("key", json!({"path": "/b.mp4", "size": [1920, 1080]}));
    let changed = (
        RefusalCode::OperationMismatch,
        reasons::OPERATION_CHANGED.to_owned(),
    );
    assert_eq!(code(hub.recall(link, &other, at(1))), changed);
    // Ключ принадлежит клиенту и проекту.
    let neighbour = client(&mut hub, "two");
    let answer = hub.recall(neighbour, &other, at(1));
    assert_eq!(answer, Ok(Recall::New));
    let elsewhere = Operation {
        project: ProjectId::new("other film").unwrap(),
        ..other
    };
    let answer = hub.recall(link, &elsewhere, at(1));
    assert_eq!(answer, Ok(Recall::New));
}

/// Под ключом остаётся первый ответ, что бы ни пришло следом. Иначе отказ стёр бы квитанцию сделанного, и дело сделали бы ещё раз.
#[test]
fn the_first_answer_stays() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let first = export("key", json!({"path": "/a.mp4"}));
    hub.remember(link, &first, kept(json!("done")), at(0));
    let other = export("key", json!({"path": "/b.mp4"}));
    for late in [&first, &other] {
        let refusal = Refusal::new(RefusalCode::OperationMismatch);
        hub.remember(link, late, refusal, at(0));
        let answer = hub.recall(link, &first, at(0));
        assert_eq!(answer, Ok(Recall::Repeated(done(json!("done")))));
    }
}

/// Повтор после «подожди» должен исполниться, а не получить «подожди» навсегда.
#[test]
fn only_final_answers_are_remembered() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let wait = export("wait", json!({}));
    let busy = Refusal::new(RefusalCode::NotReady);
    hub.remember(link, &wait, busy, at(0));
    assert_eq!(hub.recall(link, &wait, at(0)), Ok(Recall::New));
    let wrong = export("wrong", json!({}));
    let refused = Refusal::new(RefusalCode::OutOfRange);
    hub.remember(link, &wrong, refused.clone(), at(0));
    let answer = hub.recall(link, &wrong, at(0));
    let refused = Reply::Refused(Arc::new(refused));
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
        assert_eq!(hub.recall(link, &keys[index], now), Ok(Recall::New));
        hub.remember(link, &keys[index], kept(json!(index)), now);
    };
    for index in 0..3 {
        remember(&mut hub, index, at(index as u64));
    }
    assert_eq!(code(hub.recall(link, &keys[0], at(3))), unknown);
    let kept = hub.recall(link, &keys[1], at(3));
    assert_eq!(kept, Ok(Recall::Repeated(done(json!(1)))));
    // Ответу, который помещается, выходит срок.
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(101)));
    assert_eq!(code(hub.recall(link, &keys[1], at(101))), unknown);
    assert!(hub.recall(link, &keys[2], at(101)).is_ok());
    // Новой операции память о старых не мешает.
    remember(&mut hub, 3, at(101));
    assert!(hub.recall(link, &keys[3], at(101)).is_ok());
}

/// Ответ о правке тысяч клипов тяжёл. Он вытесняет старые, но сам остаётся: его повтор вероятнее всего.
#[test]
fn a_huge_answer_makes_room_for_itself() {
    let mut few = limits();
    few.operations.answers = 5;
    let mut hub = hub_with(few);
    let link = client(&mut hub, "one");
    let keys = ["small", "huge", "next"].map(|id| export(id, json!({})));
    hub.remember(link, &keys[0], kept(json!(null)), at(0));
    let clip = |id| Touched {
        object: ObjectId::Clip(id),
        place: Place::root(VariantId(1)),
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
    hub.remember(link, &keys[1], receipt, at(0));
    let unknown = RefusalCode::OutcomeUnknown;
    assert_eq!(code(hub.recall(link, &keys[0], at(0))).0, unknown);
    let repeated = hub.recall(link, &keys[1], at(0)).unwrap();
    let Recall::Repeated(Reply::Receipt(receipt)) = repeated else {
        panic!("квитанция на месте");
    };
    assert!(receipt.repeated);
    assert_eq!(receipt.touched.len(), 1000);
    hub.remember(link, &keys[2], kept(json!(null)), at(0));
    assert_eq!(code(hub.recall(link, &keys[1], at(0))).0, unknown);
    assert!(hub.recall(link, &keys[2], at(0)).is_ok());
}

/// Право забрали. Прежний ответ — тоже выдача, и её больше нет.
#[test]
fn a_repeat_does_not_go_around_a_revoked_right() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = client(&mut hub, "one");
    let done = export("key", json!({}));
    hub.remember(link, &done, kept(json!({"path": "/films/a.mp4"})), at(0));
    hub.set_rights(owner, &connector("one"), Rights::default(), at(1))
        .unwrap();
    let refusal = code(hub.recall(link, &done, at(1)));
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

fn receipt(id: &str, revision: u64) -> Receipt {
    Receipt {
        operation: operation(id),
        revision: Revision(revision),
        mode: EditMode::Apply,
        created: Vec::new(),
        touched: Vec::new(),
        consequences: Vec::new(),
        repeated: false,
        gesture: None,
    }
}

/// Стёрлась и отметка о ключе. Правка, которая смотрела на версию тех времён, могла быть уже выполнена: её не
/// выполняют второй раз, даже ничего о ней не помня. Свежей это не касается.
#[test]
fn an_edit_from_a_forgotten_time_is_never_new() {
    let mut few = limits();
    few.operations.answers = 1;
    few.operations.forgotten = 2;
    let mut hub = hub_with(few);
    let link = client(&mut hub, "one");
    let edit = |index: u64| Operation {
        based_on: BasedOn::Revision(VariantId::MAIN, Revision(index)),
        ..export(&format!("edit-{index}"), json!({}))
    };
    for index in 0..10 {
        let answer = hub.recall(link, &edit(index), at(0));
        assert_eq!(answer, Ok(Recall::New), "{index}");
        let reply = receipt(&format!("edit-{index}"), index + 1);
        hub.remember(link, &edit(index), reply, at(0));
    }
    for index in 0..9 {
        let answer = code(hub.recall(link, &edit(index), at(0)));
        assert_eq!(answer.0, RefusalCode::OutcomeUnknown, "{index}");
    }
    assert!(matches!(
        hub.recall(link, &edit(9), at(0)),
        Ok(Recall::Repeated(_))
    ));
}

/// Та же просьба под тем же ключом, но проект уже другой: ни прежнего ответа, ни второго исполнения. Другая просьба под этим
/// ключом — обычная новая.
#[test]
fn a_request_of_the_former_project_is_not_done_again() {
    let mut hub = hub();
    let link = client(&mut hub, "one");
    let first = export("save", json!({}));
    hub.remember(link, &first, kept(json!("saved")), at(0));
    let elsewhere = |operation: Operation| Operation {
        project: ProjectId::new("next film").unwrap(),
        ..operation
    };
    let answer = code(hub.recall(link, &elsewhere(first.clone()), at(0)));
    let former = reasons::OPERATION_OF_FORMER_PROJECT.to_owned();
    assert_eq!(answer, (RefusalCode::OutcomeUnknown, former));
    let other = elsewhere(export("save", json!({"as": "copy"})));
    let answer = hub.recall(link, &other, at(0));
    assert_eq!(answer, Ok(Recall::New));
    hub.remember(link, &other, kept(json!("copied")), at(0));
    for (operation, reply) in [(first, "saved"), (other, "copied")] {
        let answer = hub.recall(link, &operation, at(0));
        assert_eq!(answer, Ok(Recall::Repeated(done(json!(reply)))));
    }
}
