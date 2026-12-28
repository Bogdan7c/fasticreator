//! Живая правка чужого клиента: пробы, их номера, чужая работа под рукой и конец жеста.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    desk::{Client, Desk, clips, fade, mark, turn},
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

fn opacity_in_hand(client: &Client, clip: &str) -> f64 {
    let state = DocumentState::WithMyPreview;
    let read = client.read_as("object.get", json!({ "object": clip }), state, None);
    read.unwrap().items["look"]["opacity"].as_f64().unwrap()
}

/// Пробу видит только её хозяин. В документ, в события и к соседям она не попадает, а подтверждённый жест — одна запись.
#[test]
fn a_preview_is_seen_by_its_owner_alone() {
    let (desk, ann, bob, clips) = two();
    bob.listen(&[Topic::Document]);
    let (was, start) = (bob.opacity(&clips[0]), desk.revision());
    ann.begin(1).unwrap();
    for number in 1..=5 {
        let preview = ann
            .show(1, number, vec![fade(&clips[0], number as f64)])
            .unwrap();
        assert_eq!((preview.number, preview.revision), (number, start));
        assert_eq!(preview.touched[0].properties, ["look.opacity"]);
    }
    assert_eq!(opacity_in_hand(&ann, &clips[0]), 5.0);
    assert_eq!(opacity_in_hand(&bob, &clips[0]), was);
    assert_eq!(ann.opacity(&clips[0]), was);
    assert_eq!(bob.news(), []);
    assert_eq!(
        desk.document(),
        desk.session.view(desk.window).unwrap().shown
    );

    let receipt = ann.commit(1, 5, "drag").unwrap();
    assert_eq!(receipt.gesture, Some(GestureId(1)));
    assert_eq!(receipt.revision, Revision(start.0 + 1));
    assert_eq!(bob.opacity(&clips[0]), 5.0);
    let edits = bob.news();
    let edits = edits
        .iter()
        .filter(|body| matches!(body, EventBody::Edited { .. }));
    assert_eq!(edits.count(), 1);
    ann.undo("undo", receipt.revision).unwrap();
    assert_eq!(bob.opacity(&clips[0]), was, "весь жест снят одним шагом");
}

/// Пробы приходят не по порядку. Опоздавшая свежую не затирает, а подтвердить можно только последнюю показанную.
#[test]
fn a_late_preview_does_not_overwrite_a_fresh_one() {
    let (_desk, ann, _, clips) = two();
    ann.begin(1).unwrap();
    ann.show(1, 5, vec![fade(&clips[0], 50.0)]).unwrap();
    let late = ann.show(1, 3, vec![fade(&clips[0], 30.0)]).unwrap_err();
    assert_eq!(late.reason.as_deref(), Some(reasons::GESTURE_LATE));
    assert_eq!(late.details["shown"], json!(5));
    assert_eq!(opacity_in_hand(&ann, &clips[0]), 50.0);
    // Ответ на пробу потерялся, и клиент прислал её ещё раз.
    let again = ann.show(1, 5, vec![fade(&clips[0], 50.0)]).unwrap();
    assert_eq!(again.touched[0].properties, ["look.opacity"]);
    // Другая проба под тем же номером — не она.
    let other = ann.show(1, 5, vec![fade(&clips[0], 55.0)]).unwrap_err();
    assert_eq!(other.reason.as_deref(), Some(reasons::GESTURE_LATE));
    let wrong = ann.commit(1, 3, "commit old").unwrap_err();
    assert_eq!(wrong.reason.as_deref(), Some(reasons::GESTURE_OTHER_NUMBER));
    ann.commit(1, 5, "commit").unwrap();
    assert_eq!(ann.opacity(&clips[0]), 50.0);
}

/// Пока рука держит клип, другой меняет документ. Подтвердить то, чего клиент не видел, нельзя: сперва ему показывают новую
/// пробу. Чужая правка при этом цела.
#[test]
fn a_foreign_edit_under_the_hand_is_shown_before_the_commit() {
    let (desk, ann, bob, clips) = two();
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    bob.send("turn", vec![turn(&clips[0], 30.0)]).unwrap();
    let after_bob = desk.revision();
    let refusal = ann.commit(1, 1, "blind").unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_RECOUNTED));
    let shown: Preview = serde_json::from_value(refusal.details["preview"].clone()).unwrap();
    assert_eq!((shown.number, shown.revision), (1, after_bob));
    assert_eq!(shown.touched[0].properties, ["look.opacity"]);
    // Повтор той же просьбы — тот же отказ: увидел клиент новую пробу или нет, ядро по нему не узнает.
    let again = ann.commit(1, 1, "blind").unwrap_err();
    assert_eq!(again, refusal);
    assert_eq!(desk.revision(), after_bob);
    ann.commit(1, 1, "seen").unwrap();
    let look = bob
        .read("object.get", json!({ "object": clips[0] }))
        .unwrap()
        .items["look"]
        .clone();
    assert_eq!(
        (&look["opacity"], &look["rotation"]),
        (&json!(40.0), &json!(30.0))
    );
}

/// Другой убрал клип, который тянут. Жест снят, клиент знает почему, а начать новый ему ничто не мешает.
#[test]
fn a_gesture_whose_ground_is_gone_is_lost_with_a_reason() {
    let (desk, ann, bob, clips) = two();
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    let delete = common::desk::command("clip.delete", json!({ "clips": [clips[0]] }));
    bob.send("delete", vec![delete]).unwrap();
    let after_bob = desk.revision();
    let refusal = ann.commit(1, 1, "commit").unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_LOST));
    assert_eq!(refusal.details["why"], json!("clip.not_found"));
    assert_eq!(desk.revision(), after_bob);
    assert_eq!(ann.situation().gesture, None);
    ann.begin(2).unwrap();
    ann.show(2, 1, vec![fade(&clips[1], 40.0)]).unwrap();
    ann.commit(2, 1, "next").unwrap();
}

/// Созданное под рукой зовётся именем пробы: и в ответе, и в чтении. Настоящий номер оно получает вместе с подтверждением.
#[test]
fn things_made_in_hand_have_no_numbers_yet() {
    let (_desk, ann, bob, _) = two();
    ann.begin(1).unwrap();
    let preview = ann.show(1, 1, vec![mark(1.25), mark(1.75)]).unwrap();
    let names: Vec<_> = preview
        .created
        .iter()
        .map(|one| one.object.to_string())
        .collect();
    assert_eq!(names, ["marker:new-1", "marker:new-2"]);
    let state = DocumentState::WithMyPreview;
    let read =
        |client: &Client| client.read_as("object.get", json!({ "object": names[1] }), state, None);
    let mine = read(&ann).unwrap().items;
    assert_eq!(
        (&mine["marker"], &mine["at"]),
        (&json!(names[1]), &json!("1.75s"))
    );
    assert_eq!(
        read(&bob).unwrap_err().code,
        RefusalCode::NotFound,
        "чужой пробы нет"
    );
    let receipt = ann.commit(1, 1, "marks").unwrap();
    assert_eq!(receipt.created.len(), 2);
    for created in receipt.created {
        assert!(!matches!(created.object, ObjectId::New { .. }));
        bob.read("object.get", json!({ "object": created.object }))
            .unwrap();
    }
}

/// Движение и связь — части клипов, и среди изменённых объектов их не видно. Но клиент их назвал, поэтому и проба, и квитанция
/// обязаны сказать, что они появились. А отказ не выдаёт номеров ничьего.
#[test]
fn parts_made_in_hand_are_reported_too() {
    let (_desk, ann, _, clips) = two();
    let named = |label: &str, own: Command| Command {
        created_as: Some(label.to_owned()),
        ..own
    };
    let pulse =
        json!({ "cycle": { "kind": "pulse", "period": "1s", "strength": 50.0, "unit": "whole" } });
    let motion = json!({ "clip": clips[0], "motion": pulse });
    let made = vec![
        named("pulse", common::desk::command("motion.add", motion)),
        named("mark", mark(1.25)),
    ];
    let labels = |created: &[Named]| -> Vec<String> {
        let mut labels: Vec<_> = created.iter().filter_map(|one| one.name.clone()).collect();
        labels.sort();
        labels
    };
    ann.begin(1).unwrap();
    for number in 1..=2 {
        let preview = ann.show(1, number, made.clone()).unwrap();
        assert_eq!(labels(&preview.created), ["mark", "pulse"]);
        let twice = [made.clone(), vec![mark(1.25)]].concat();
        let refusal = ann.show(1, number + 10, twice).unwrap_err();
        assert_eq!(refusal.command, Some(2));
        assert_eq!(refusal.details["by"], json!("marker:new-2"), "{refusal:?}");
    }
    let receipt = ann.commit(1, 2, "made").unwrap();
    assert_eq!(labels(&receipt.created), ["mark", "pulse"]);
    for one in &receipt.created {
        assert!(!matches!(one.object, ObjectId::New { .. }), "{one:?}");
    }
}

/// Проба, которую документ не принял, прежнюю не портит. Отказ называет команду.
#[test]
fn a_refused_preview_leaves_the_last_one() {
    let (_desk, ann, _, clips) = two();
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    let refusal = ann.show(1, 2, vec![fade("clip:99999", 1.0)]).unwrap_err();
    assert_eq!(
        (refusal.code, refusal.command),
        (RefusalCode::NotFound, Some(0))
    );
    assert_eq!(opacity_in_hand(&ann, &clips[0]), 40.0);
    ann.commit(1, 1, "commit").unwrap();
}

/// Отмена, обрыв и отзыв права снимают жест, и в документе от него ничего нет.
#[test]
fn a_gesture_ends_with_its_owner() {
    let (desk, ann, bob, clips) = two();
    let start = desk.document();
    ann.begin(1).unwrap();
    // Ответ на начало потерялся: тот же жест второй раз не открывают.
    ann.begin(1).unwrap();
    assert_eq!(code(ann.begin(2)).1, "gesture.open");
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    let step = GestureStep::Cancel {
        gesture: GestureId(1),
    };
    let cancelled = ann.ask(Request::Gesture(step));
    assert!(
        matches!(cancelled, ServerMessage::Done { .. }),
        "{cancelled:?}"
    );
    assert_eq!(code(ann.commit(1, 1, "commit")).1, reasons::GESTURE_OVER);
    assert_eq!(code(ann.show(1, 2, vec![])).1, reasons::GESTURE_OVER);

    bob.begin(7).unwrap();
    bob.show(7, 1, vec![fade(&clips[0], 30.0)]).unwrap();
    desk.session.disconnect(bob.link);
    let back = desk.come("bob");
    assert_eq!(back.situation().gesture, None);

    ann.begin(3).unwrap();
    ann.show(3, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    let reads = vec![common::allow(Right::ReadProject)];
    desk.session
        .set_rights(
            desk.window,
            &common::connector("ann"),
            common::rights(reads),
        )
        .unwrap();
    assert_eq!(ann.situation().gesture, None);
    assert_eq!(code(ann.commit(3, 1, "after")).1, reasons::GESTURE_OVER);
    assert_eq!(desk.document(), start);
}

/// Нажали и вернули на место: истории такой жест не касается, а клиент получает квитанцию без перемен.
#[test]
fn a_gesture_that_came_back_changes_nothing() {
    let (desk, ann, _, clips) = two();
    let (start, was) = (desk.revision(), ann.opacity(&clips[0]));
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 1.0)]).unwrap();
    ann.show(1, 2, vec![fade(&clips[0], was)]).unwrap();
    let receipt = ann.commit(1, 2, "nothing").unwrap();
    assert_eq!((receipt.revision, receipt.touched.len()), (start, 0));
    assert!(!ann.situation().can_undo);
    assert!(ann.commit(1, 2, "nothing").unwrap().repeated);
}

/// Две пробы идут навстречу: пока одна готовится, вторая, свежее, уже на месте. Первая опоздала, хоть и пришла раньше.
#[test]
fn a_slow_preview_gives_way_to_a_quick_one() {
    let (desk, ann, _, clips) = two();
    ann.begin(1).unwrap();
    std::thread::scope(|threads| {
        let (clock, slow, clip) = (desk.clock.clone(), ann.clone(), clips[0].clone());
        let running = threads.spawn(move || {
            // Проверка номера, копия жеста, а третий вход кладёт пробу на место.
            clock.stop_me_before_entry(3);
            slow.show(1, 1, vec![fade(&clip, 10.0)])
        });
        let stopped = desk.clock.wait_until_stopped();
        ann.show(1, 2, vec![fade(&clips[0], 20.0)]).unwrap();
        drop(stopped);
        let late = running.join().unwrap().unwrap_err();
        assert_eq!(late.reason.as_deref(), Some(reasons::GESTURE_LATE));
    });
    assert_eq!(opacity_in_hand(&ann, &clips[0]), 20.0);
}
