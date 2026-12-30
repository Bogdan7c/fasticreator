//! Убрать ветку и принять из неё решают о виденном: просьба называет версию ветки. Номера веток в каждом проекте начинаются
//! заново, и без версии решённое об одной легло бы на другую.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    desk::{Client, Desk, film, mark, opened},
};
use kernel::reasons;
use protocol::{RefusalCode, Revision, VariantId};
use serde_json::{Value, json};

const GONE: (RefusalCode, &str) = (RefusalCode::Conflict, reasons::VARIANT_CHANGED_SINCE);

fn refused(answer: Result<Value, protocol::Refusal>) -> (RefusalCode, String) {
    code(answer)
}

/// Владелец и ветка с одной своей меткой.
fn trial() -> (Desk, Client, VariantId) {
    let desk = Desk::new();
    let window = desk.owner();
    let made = window.branch("Trial");
    window.send_in(made, "first", vec![mark(1.0)]).unwrap();
    (desk, window, made)
}

fn seen_of(client: &Client, variant: VariantId) -> Revision {
    let found = client.list().into_iter().find(|own| own.id == variant);
    found.expect("ветка на месте").revision
}

fn remove(client: &Client, key: &str, input: Value) -> Result<Value, protocol::Refusal> {
    client.act(key, "variant.remove", input)
}

fn accept(client: &Client, key: &str, input: Value) -> Result<Value, protocol::Refusal> {
    client.act(key, "variant.accept", input)
}

#[test]
fn a_branch_that_moved_on_is_not_removed_unseen() {
    let (_desk, window, made) = trial();
    let seen = seen_of(&window, made);
    window.send_in(made, "later", vec![mark(2.0)]).unwrap();
    let kept = remove(&window, "drop", json!({ "variant": made, "at": seen }));
    let (code, reason) = refused(kept);
    assert_eq!((code, reason.as_str()), GONE);
    assert_eq!(window.list().len(), 2, "ветка цела");
    let at = seen_of(&window, made);
    remove(&window, "drop again", json!({ "variant": made, "at": at })).unwrap();
    assert_eq!(window.list().len(), 1);
}

#[test]
fn without_the_version_seen_nothing_is_removed_or_accepted() {
    let (_desk, window, made) = trial();
    let unseen = (RefusalCode::Malformed, reasons::VARIANT_UNSEEN.to_owned());
    for (key, at) in [("absent", None), ("null", Some(Value::Null))] {
        let mut gone = json!({ "variant": made });
        let mut taken = json!({ "from": made });
        if let Some(at) = at {
            gone["at"] = at.clone();
            taken["at"] = at;
        }
        assert_eq!(refused(remove(&window, key, gone)), unseen);
        let key = format!("{key} accept");
        assert_eq!(refused(accept(&window, &key, taken)), unseen);
    }
    assert_eq!(window.list().len(), 2);
    assert_eq!(
        window.past(VariantId::MAIN).len(),
        0,
        "в главную ничего не легло"
    );
}

/// Ветка номер два есть и в следующем проекте, но это другая ветка: решённое о прежней её не трогает.
#[test]
fn a_version_seen_in_the_former_project_decides_nothing_about_the_next() {
    let (desk, window, made) = trial();
    let seen = seen_of(&window, made);
    desk.host.open(opened(film())).unwrap();
    // Обстановку программа перечитала, номер события свежий. Прежней осталась только версия, о которой она решала.
    let fresh = window.situation().event;
    let name = json!({ "name": "Another" });
    let next = window.act_seeing(fresh, "another", "variant.make", name);
    let next: VariantId = serde_json::from_value(next.unwrap()["id"].clone()).unwrap();
    window.send_in(next, "theirs", vec![mark(3.0)]).unwrap();
    assert_eq!(next, made, "номер тот же");
    let replaced = (RefusalCode::Conflict, reasons::PROJECT_REPLACED.to_owned());
    let gone = json!({ "variant": made, "at": seen });
    let gone = window.act_seeing(fresh, "drop", "variant.remove", gone);
    assert_eq!(refused(gone), replaced);
    let taken = json!({ "from": made, "at": seen });
    let taken = window.act_seeing(fresh, "take", "variant.accept", taken);
    assert_eq!(refused(taken), replaced);
    assert_eq!(window.list().len(), 2);
    assert_eq!(window.past(VariantId::MAIN).len(), 0);
}

/// Версия, которой у этой ветки не было, ничего не решает.
#[test]
fn a_version_the_branch_never_had_removes_nothing() {
    let (_desk, window, made) = trial();
    let never = Revision(seen_of(&window, made).0 + 1000);
    let gone = remove(&window, "drop", json!({ "variant": made, "at": never }));
    let unknown = (RefusalCode::Malformed, reasons::REVISION_UNKNOWN.to_owned());
    assert_eq!(refused(gone), unknown);
    assert_eq!(window.list().len(), 2);
}
