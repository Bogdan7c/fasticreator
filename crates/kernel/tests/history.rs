//! Отмена и повтор чужого клиента: он снимает своё, не трогая работы остальных.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    desk::{Client, Desk, clips, command, fade, turn},
};
use kernel::*;
use protocol::*;
use serde_json::json;

fn two() -> (Desk, Client, Client, Vec<String>) {
    let desk = Desk::new();
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    (desk, ann, bob, clips)
}

/// Между правкой и её отменой работал другой. Его правка цела, а событие называет, что именно сняли.
#[test]
fn an_undo_takes_back_only_its_own() {
    let (desk, ann, bob, clips) = two();
    let was = ann.opacity(&clips[0]);
    ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    bob.send("turn", vec![turn(&clips[0], 30.0)]).unwrap();
    bob.listen(&[Topic::Document]);
    let undone = ann.undo("undo", desk.revision()).unwrap();
    assert_eq!(undone.touched[0].properties, ["look.opacity"]);
    let look = |client: &Client| {
        client
            .read("object.get", json!({ "object": clips[0] }))
            .unwrap()
            .items["look"]
            .clone()
    };
    assert_eq!(
        (&look(&bob)["opacity"], &look(&bob)["rotation"]),
        (&json!(was), &json!(30.0))
    );
    let EventBody::Undone {
        undone: what,
        revision,
        ..
    } = &bob.news()[0]
    else {
        panic!("ждали отмены");
    };
    assert_eq!(
        (what, *revision),
        (&common::operation("fade"), undone.revision)
    );
    ann.redo("redo", undone.revision).unwrap();
    assert_eq!(ann.opacity(&clips[0]), 40.0);
    let EventBody::Undone { undone: what, .. } = &bob.news()[0] else {
        panic!("ждали повтора");
    };
    assert_eq!(
        what,
        &common::operation("undo"),
        "повтор обращает саму отмену"
    );
}

/// То же место после ann менял bob. Отмена не решает за него, а говорит, с кем спор.
#[test]
fn an_undo_over_foreign_work_is_a_dispute() {
    let (desk, ann, bob, clips) = two();
    ann.send("ann", vec![fade(&clips[0], 40.0)]).unwrap();
    let theirs = bob.send("bob", vec![fade(&clips[0], 70.0)]).unwrap();
    let refusal = ann.undo("undo", desk.revision()).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let changed = refusal.conflicts[0].changed.clone().unwrap();
    assert_eq!((changed.by, changed.at), (Some(bob.id()), theirs.revision));
    assert_eq!(ann.opacity(&clips[0]), 70.0);
    bob.undo("bob undo", theirs.revision).unwrap();
}

/// Клиент просит снять то, что видел последним, но успел правкой позже. Снимать другое вместо этого нельзя.
#[test]
fn an_undo_seen_from_the_past_is_refused() {
    let (desk, ann, _, clips) = two();
    let seen = ann
        .send("one", vec![fade(&clips[0], 40.0)])
        .unwrap()
        .revision;
    let last = ann
        .send("two", vec![fade(&clips[1], 50.0)])
        .unwrap()
        .revision;
    let refusal = ann.undo("late", seen).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::HISTORY_MOVED_ON));
    assert_eq!(refusal.details["revision"], json!(last.0));
    assert_eq!(desk.revision(), last);
}

/// У пришедшего своих правок нет, и чужих ему не снять. Пока идёт жест, шагать тоже некуда.
#[test]
fn there_is_nothing_to_undo_for_a_newcomer() {
    let (desk, ann, bob, clips) = two();
    ann.send("ann", vec![fade(&clips[0], 40.0)]).unwrap();
    assert!(!bob.situation().can_undo && ann.situation().can_undo);
    assert_eq!(
        code(bob.undo("undo", desk.revision())).1,
        reasons::HISTORY_ENDED
    );
    ann.begin(1).unwrap();
    assert_eq!(code(ann.undo("undo", desk.revision())).1, "gesture.open");
}

/// Отмена встречает чужую правку на полпути: её готовят заново поверх новой версии, и пропадать не приходится никому.
#[test]
fn an_undo_overtaken_by_an_edit_is_made_again() {
    let (desk, ann, bob, clips) = two();
    let was = ann.opacity(&clips[0]);
    let seen = ann
        .send("fade", vec![fade(&clips[0], 40.0)])
        .unwrap()
        .revision;
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(2);
            client.undo("undo", seen)
        });
        let stopped = desk.clock.wait_until_stopped();
        bob.send("turn", vec![turn(&clips[0], 30.0)]).unwrap();
        drop(stopped);
        running.join().unwrap().unwrap();
    });
    let look = bob
        .read("object.get", json!({ "object": clips[0] }))
        .unwrap()
        .items["look"]
        .clone();
    assert_eq!(
        (&look["opacity"], &look["rotation"]),
        (&json!(was), &json!(30.0))
    );
}

/// Правка, которая создала клип, а другой его уже доработал. Отмена создания спорит с его работой.
#[test]
fn undoing_a_creation_minds_what_others_added() {
    let (desk, ann, bob, _) = two();
    let placed = json!({ "captions": [
        { "text": "Ann", "timeline": { "start": "0s", "end": "1s" } },
    ] });
    let made = ann
        .send("title", vec![command("captions.place", placed)])
        .unwrap();
    let clip = made
        .created
        .iter()
        .find(|one| one.object.kind() == ObjectKind::Clip)
        .unwrap();
    bob.send("fade", vec![fade(&clip.object.to_string(), 40.0)])
        .unwrap();
    let refusal = ann.undo("undo", desk.revision()).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    assert_eq!(
        refusal.conflicts[0].changed.clone().unwrap().by,
        Some(bob.id())
    );
}
