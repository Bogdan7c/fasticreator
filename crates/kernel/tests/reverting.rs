//! Владелец отменяет работу чужого клиента: одну правку или всё с какой-то. Остальное цело, а автор об этом узнаёт.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    START, allow,
    branch::everything_of,
    code,
    desk::{Client, Desk, MAIN, clips, fade, mark, turn},
};
use kernel::*;
use protocol::*;
use serde_json::json;

struct Table {
    desk: Desk,
    ann: Client,
    bob: Client,
    window: Client,
    clips: Vec<String>,
}

fn table() -> Table {
    let desk = Desk::new();
    let (ann, bob, window) = (desk.editor("ann"), desk.editor("bob"), desk.owner());
    let clips = clips(&desk.document());
    Table {
        desk,
        ann,
        bob,
        window,
        clips,
    }
}

fn rotation(client: &Client, clip: &str) -> f64 {
    client.look_in(MAIN, clip)["rotation"].as_f64().unwrap()
}

#[test]
fn the_owner_takes_back_one_edit_or_all_the_work() {
    let Table {
        ann,
        bob,
        window,
        clips,
        ..
    } = table();
    let was = ann.opacity(&clips[0]);
    let first = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    let second = ann.send("two", vec![turn(&clips[1], 15.0)]).unwrap();
    bob.send("bobs", vec![turn(&clips[0], 5.0)]).unwrap();
    window.send("own", vec![fade(&clips[1], 70.0)]).unwrap();
    ann.send("three", vec![mark(1.0)]).unwrap();
    ann.listen(&[Topic::Document]);

    let edit = (MAIN, first.revision);
    let done = window.revert("one back", edit, Reach::ThisEdit).unwrap();
    assert_eq!(done.client, Some(ann.id()));
    assert_eq!(done.undone, [common::operation("one")]);
    assert_eq!(ann.opacity(&clips[0]), was);
    assert_eq!(rotation(&ann, &clips[0]), 5.0, "правка соседа цела");
    let EventBody::Reverted { of, undone, .. } = &ann.news()[0] else {
        panic!("автор узнаёт об этом событием");
    };
    assert_eq!((of, undone), (&Some(ann.id()), &done.undone));

    let edit = (MAIN, second.revision);
    let done = window.revert("the rest", edit, Reach::FromHereOn).unwrap();
    assert_eq!(done.undone, ["three", "two"].map(common::operation));
    assert_eq!(rotation(&ann, &clips[1]), 0.0);
    assert_eq!(ann.opacity(&clips[1]), 70.0);
    // У автора этих правок больше нет: вернуть он их не может, а владелец — одним шагом.
    assert_eq!(
        code(ann.undo("late", ann.revision())).1,
        reasons::HISTORY_ENDED
    );
    window.undo_in(MAIN, "bring back").unwrap();
    assert_eq!(rotation(&ann, &clips[1]), 15.0);
    assert_eq!(ann.opacity(&clips[0]), was);
}

/// Чужую работу отменяет только владелец. Свою, даже не последнюю, — и сам автор.
#[test]
fn a_guest_takes_back_only_its_own() {
    let Table {
        ann, bob, clips, ..
    } = table();
    let theirs = bob.send("bobs", vec![turn(&clips[0], 5.0)]).unwrap();
    let own = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    ann.send("two", vec![turn(&clips[1], 15.0)]).unwrap();
    let edit = (MAIN, theirs.revision);
    let refused = code(ann.revert("sneak", edit, Reach::ThisEdit));
    assert_eq!(
        refused,
        (
            RefusalCode::Forbidden,
            reasons::HISTORY_NOT_YOURS.to_owned()
        )
    );
    assert_eq!(rotation(&ann, &clips[0]), 5.0);
    let edit = (MAIN, own.revision);
    ann.revert("own", edit, Reach::ThisEdit).unwrap();
    assert_eq!(rotation(&ann, &clips[1]), 15.0);
    let again = code(ann.revert("again", edit, Reach::ThisEdit));
    assert_eq!(again.1, reasons::HISTORY_NO_SUCH_EDIT);
}

/// Человек правил поверх. Молча его выбор не пропадает: отказ называет часть, и документ прежний.
#[test]
fn work_that_others_built_on_is_held() {
    let Table {
        ann,
        bob,
        window,
        clips,
        ..
    } = table();
    let first = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    ann.send("two", vec![turn(&clips[1], 15.0)]).unwrap();
    bob.send("over", vec![fade(&clips[0], 41.0)]).unwrap();
    let before = window.revision_of(MAIN);
    let edit = (MAIN, first.revision);
    let held = window.revert("all", edit, Reach::FromHereOn).unwrap_err();
    assert_eq!(held.code, RefusalCode::Conflict);
    assert_eq!(held.conflicts.len(), 1);
    assert_eq!(held.conflicts[0].part.as_deref(), Some("look.opacity"));
    let changed = held.conflicts[0].changed.clone().unwrap();
    assert_eq!(changed.by, Some(bob.id()));
    assert_eq!(window.revision_of(MAIN), before);
}

/// Человек трогал ту же ручку и вернул ровно то число, что стояло. Это его выбор, и чужая отмена его не снимает.
#[test]
fn a_value_put_back_by_hand_is_a_choice_too() {
    let Table {
        ann, window, clips, ..
    } = table();
    let first = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    window.send("away", vec![fade(&clips[0], 70.0)]).unwrap();
    window.send("back", vec![fade(&clips[0], 40.0)]).unwrap();
    let edit = (MAIN, first.revision);
    let held = window.revert("revert", edit, Reach::ThisEdit).unwrap_err();
    assert_eq!(held.code, RefusalCode::Conflict);
    assert_eq!(window.opacity(&clips[0]), 40.0);
}

/// Отменить можно и работу того, кого уже нет: правки его в истории остались.
#[test]
fn the_work_of_someone_gone_can_be_taken_back() {
    let Table {
        desk,
        ann,
        window,
        clips,
        ..
    } = table();
    let was = window.opacity(&clips[0]);
    ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    desk.session.expel(desk.window, ann.id()).unwrap();
    desk.clock.pass(3600);
    desk.host.tick();
    let last = window.past(MAIN)[0].clone();
    assert_eq!((last.client, last.is_yours), (None, false));
    let edit = (MAIN, last.revision);
    window.revert("back", edit, Reach::FromHereOn).unwrap();
    assert_eq!(window.opacity(&clips[0]), was);
}

/// Владелец отменил принятую клиентом работу ветки: её начало вернулось, и работа снова ждёт решения.
#[test]
fn a_reverted_acceptance_waits_again() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = ann.opacity(&clips[0]);
    let made = ann.branch("bright");
    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let done = ann.accept("accept", &everything_of(made)).unwrap();
    assert_eq!(ann.compared(made), []);
    let edit = (MAIN, done.receipt.revision);
    window.revert("no", edit, Reach::ThisEdit).unwrap();
    assert_eq!(window.opacity(&clips[0]), was);
    assert_eq!(ann.compared(made).len(), 1);
    assert_eq!(ann.opacity_in(made, &clips[0]), 40.0);
    // Передумал — вернул отменой, и принимать снова нечего.
    window.undo_in(MAIN, "yes").unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
    assert_eq!(ann.compared(made), []);
    window.redo_in(MAIN, "no after all").unwrap();
    window.accept("mine", &everything_of(made)).unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
}

/// Отменили разом два принятия, а потом передумали. Начало ветки идёт за документом в обе стороны, сколько бы раз ни шагали.
#[test]
fn a_reverted_row_of_acceptances_comes_back_whole() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = ann.opacity(&clips[0]);
    let made = ann.branch("bright");
    let accepted = [40.0, 20.0].map(|opacity| {
        let key = format!("fade {opacity}");
        ann.send_in(made, &key, vec![fade(&clips[0], opacity)])
            .unwrap();
        let key = format!("accept {opacity}");
        ann.accept(&key, &everything_of(made)).unwrap()
    });
    assert_eq!(ann.compared(made), []);
    let edit = (MAIN, accepted[0].receipt.revision);
    window.revert("no", edit, Reach::FromHereOn).unwrap();
    assert_eq!(window.opacity(&clips[0]), was);
    let base = |client: &Client| {
        let found = client.compare(made).into_iter();
        found
            .map(|one| (one.side, one.base.unwrap()["look.opacity"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(base(&ann), [(Side::Theirs, json!(was))]);
    for round in 0..3 {
        window.undo_in(MAIN, &format!("back {round}")).unwrap();
        assert_eq!(window.opacity(&clips[0]), 20.0);
        // Начало снова там же, где документ: разошедшегося нет.
        assert_eq!(base(&ann), [], "шаг {round}");
        window.redo_in(MAIN, &format!("again {round}")).unwrap();
        assert_eq!(window.opacity(&clips[0]), was);
        assert_eq!(base(&ann), [(Side::Theirs, json!(was))], "шаг {round}");
    }
}

/// Отмену принятого в истории не выдают за работу, пришедшую из ветки.
#[test]
fn a_revert_is_not_work_of_the_branch() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let done = ann.accept("accept", &everything_of(made)).unwrap();
    assert_eq!(window.past(MAIN)[0].from_variant, Some(made));
    let edit = (MAIN, done.receipt.revision);
    window.revert("no", edit, Reach::ThisEdit).unwrap();
    assert_eq!(window.past(MAIN)[0].from_variant, None);
}

/// Отмена чужого в ветке касается только ветки, а повтор просьбы второй раз ничего не снимает.
#[test]
fn a_repeated_revert_is_done_once() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    let edits = [40.0, 30.0].map(|opacity| {
        let key = format!("fade {opacity}");
        ann.send_in(made, &key, vec![fade(&clips[0], opacity)])
            .unwrap()
    });
    let edit = (made, edits[1].revision);
    let done = window.revert("back", edit, Reach::ThisEdit).unwrap();
    let again = window.revert("back", edit, Reach::ThisEdit).unwrap();
    assert_eq!(again.receipt.revision, done.receipt.revision);
    assert!(again.receipt.repeated);
    assert_eq!(ann.opacity_in(made, &clips[0]), 40.0);
    assert_eq!(window.revision_of(made), done.receipt.revision);
}

/// Пока отмену готовили, вышла другая правка. Отмена легла поверх неё, а не вместо.
#[test]
fn a_late_revert_is_prepared_again() {
    let Table {
        desk,
        ann,
        bob,
        window,
        clips,
    } = table();
    let was = ann.opacity(&clips[0]);
    let first = ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), window.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.revert("back", (MAIN, first.revision), Reach::ThisEdit)
        });
        let stopped = desk.clock.wait_until_stopped();
        bob.send("meanwhile", vec![turn(&clips[0], 12.0)]).unwrap();
        drop(stopped);
        running.join().unwrap().unwrap();
    });
    assert_eq!(ann.opacity(&clips[0]), was);
    assert_eq!(rotation(&ann, &clips[0]), 12.0);
}

/// Пока отменяли принятое, ветка взяла свежее из главной. Документ главной тот же, а начало ветки уже другое: взятое в нём
/// остаётся, иначе следующая правка человека спорила бы с его же прежней.
#[test]
fn a_revert_notices_that_the_branch_was_refreshed() {
    let Table {
        desk,
        ann,
        window,
        clips,
        ..
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "fade", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let done = ann.accept("accept", &everything_of(made)).unwrap();
    window.send("own", vec![turn(&clips[0], 12.0)]).unwrap();
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), window.clone());
        let edit = (MAIN, done.receipt.revision);
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.revert("back", edit, Reach::ThisEdit)
        });
        let stopped = desk.clock.wait_until_stopped();
        let fresh = AcceptWork {
            into: Some(made),
            ..everything_of(MAIN)
        };
        ann.accept("refresh", &fresh).unwrap();
        drop(stopped);
        running.join().unwrap().unwrap();
    });
    window.send("again", vec![turn(&clips[0], 20.0)]).unwrap();
    let part = |part: &str| (clips[0].clone(), Some(part.to_owned()));
    let found = ann.compared(made).into_iter();
    let found: Vec<_> = found.map(|(side, clip, own)| (side, (clip, own))).collect();
    assert_eq!(
        found,
        [
            (Side::Theirs, part("look.opacity")),
            (Side::Ours, part("look.rotation"))
        ]
    );
}

#[test]
fn history_is_read_from_the_newest() {
    let Table {
        ann, window, clips, ..
    } = table();
    ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    window.send("two", vec![turn(&clips[1], 15.0)]).unwrap();
    ann.undo_in(MAIN, "undo").unwrap();
    let past = ann.past(MAIN);
    let told: Vec<_> = past
        .iter()
        .map(|one| (one.client, one.is_yours, one.is_standing))
        .collect();
    assert_eq!(
        told,
        [
            (Some(window.id()), false, true),
            (Some(ann.id()), true, false)
        ]
    );
    assert_eq!(past[0].label.as_deref(), Some("clip.set_look"));
    let gone = (MAIN, past[1].revision);
    let refused = code(window.revert("gone", gone, Reach::ThisEdit));
    assert_eq!(refused.1, reasons::HISTORY_NO_SUCH_EDIT);
    let page = ann.read_in(MAIN, "history.list", json!({ "extra": 1 }));
    assert_eq!(code(page).0, RefusalCode::Malformed);
}

/// Две одинаково названные правки различают по времени и по тому, чего они коснулись. Отмена времени не меняет, имя убранного
/// берут из прошлого, а кому названий не видно, тот узнаёт номера.
#[test]
fn an_edit_in_history_tells_when_it_was_made_and_what_it_touched() {
    let Table {
        desk, ann, clips, ..
    } = table();
    ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    desk.clock.pass(60);
    let all = clips.iter().map(|clip| fade(clip, 50.0)).collect();
    ann.send("all", all).unwrap();
    desk.clock.pass(60);
    let delete = Command {
        op: "clip.delete".to_owned(),
        input: json!({ "clips": [clips[0]] }),
        created_as: None,
    };
    ann.send("delete", vec![delete]).unwrap();
    ann.undo_in(MAIN, "undo").unwrap();
    let past = ann.past(MAIN);
    let times: Vec<_> = past.iter().map(|one| one.made_at.unwrap()).collect();
    assert_eq!(times, [START + 120, START + 60, START]);
    let names = |edit: &PastEdit| -> Vec<_> {
        let named = edit.touched.iter();
        named
            .map(|own| (own.object.to_string(), own.title.is_some()))
            .collect()
    };
    // Клип назван, хотя стоял он только до этой правки.
    assert_eq!(names(&past[0])[0], (clips[0].clone(), true));
    assert_eq!(names(&past[2]), [(clips[0].clone(), true)]);
    assert_eq!(past[2].touched_in_all, 1);
    // Назвать велено не больше двух, а посчитаны все.
    assert_eq!(past[1].touched.len(), 2);
    assert_eq!(past[1].touched_in_all, clips.len() as u64);
    assert!(clips.len() > 2);
    let blind = desk.join("blind", vec![allow(Right::ReadProject)]);
    let past = blind.past(MAIN);
    assert_eq!(names(&past[2]), [(clips[0].clone(), false)]);
    assert_eq!(
        (past[2].label.as_ref(), past[2].made_at),
        (None, Some(START))
    );
}
