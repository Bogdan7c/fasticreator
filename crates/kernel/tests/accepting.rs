//! Сравнение веток и приём работы: видно, кто что поменял, спор назван, ручная правка не затирается, а принятое — одна запись
//! истории.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    branch::{everything_of, object, only, package_in, property},
    code,
    desk::{Client, Desk, MAIN, clips, command, fade, mark, turn},
};
use kernel::*;
use protocol::*;
use serde_json::json;

struct Table {
    desk: Desk,
    ann: Client,
    window: Client,
    clips: Vec<String>,
}

fn table() -> Table {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clips = clips(&desk.document());
    Table {
        desk,
        ann,
        window,
        clips,
    }
}

const OPACITY: &str = "look.opacity";
const ROTATION: &str = "look.rotation";

fn change(side: Side, object: &str, part: &str) -> (Side, String, Option<String>) {
    (side, object.to_owned(), Some(part.to_owned()))
}

/// База, моё, их: у каждой перемены сказано, чья она, и все три значения рядом. Споры первыми.
#[test]
fn a_comparison_names_everything_that_differs() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = ann.opacity(&clips[0]);
    let made = ann.branch("bright");
    let theirs = vec![
        fade(&clips[0], 40.0),
        turn(&clips[1], 15.0),
        turn(&clips[2], 5.0),
    ];
    ann.send_in(made, "theirs", theirs).unwrap();
    let ours = vec![
        fade(&clips[0], 60.0),
        fade(&clips[1], 70.0),
        turn(&clips[2], 5.0),
    ];
    window.send("ours", ours).unwrap();
    assert_eq!(
        ann.compared(made),
        [
            change(Side::Dispute, &clips[0], OPACITY),
            change(Side::Theirs, &clips[1], ROTATION),
            change(Side::Ours, &clips[1], OPACITY),
            change(Side::Same, &clips[2], ROTATION),
        ]
    );
    let all = ann.compare(made);
    let value = |value: &Option<Value>| value.clone().unwrap()[OPACITY].clone();
    let dispute = &all[0];
    let told = [&dispute.base, &dispute.ours, &dispute.theirs].map(value);
    assert_eq!(told, [json!(was), json!(60.0), json!(40.0)]);
    assert!(dispute.title.is_some(), "у клипа есть имя");
    assert_eq!(dispute.unit.place.variant, made);
    // Только споры и только первая страница.
    let input = json!({ "only": ["dispute"] });
    let page = ann.read_in(made, "variant.compare", input).unwrap();
    assert_eq!(page.items.as_array().unwrap().len(), 1);
    assert_eq!(page.revision, ann.revision_of(made));
    // С той же стороны смотрят и наоборот: родителя сравнивают с веткой.
    let input = json!({ "with": made });
    let page = ann.read_in(MAIN, "variant.compare", input).unwrap();
    let back: Vec<Difference> = serde_json::from_value(page.items).unwrap();
    assert_eq!(back[1].side, Side::Theirs);
    assert_eq!(back[1].unit.part.as_deref(), Some(OPACITY));
    let same = json!({ "with": made });
    let refused = code(ann.read_in(made, "variant.compare", same));
    assert_eq!(refused.1, reasons::VARIANT_SAME);
}

/// Большое сравнение читают страницами, и вместе они — то же самое.
#[test]
fn a_comparison_comes_in_pages() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    let all: Vec<_> = clips.iter().map(|clip| fade(clip, 40.0)).collect();
    ann.send_in(made, "all", all).unwrap();
    let whole = ann.compare(made);
    assert_eq!(whole.len(), clips.len());
    let mut after = None;
    let mut read = Vec::new();
    loop {
        let answer = ann.ask(Request::Read(Read {
            query: "variant.compare".to_owned(),
            input: Value::Null,
            place: Place::root(made),
            state: DocumentState::Confirmed,
            at: None,
            page: Some(Page { most: 1, after }),
        }));
        let ServerMessage::Page { page, .. } = answer else {
            panic!("{answer:?}");
        };
        let items: Vec<Difference> = serde_json::from_value(page.items).unwrap();
        assert!(items.len() <= 1);
        read.extend(items);
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(read, whole);
}

/// Ответ называет версии обеих веток. Пока его читали, обе ушли вперёд, — а следующая страница о том же самом.
#[test]
fn a_comparison_names_the_versions_it_compared() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    ann.send_in(
        made,
        "theirs",
        vec![fade(&clips[0], 40.0), fade(&clips[1], 40.0)],
    )
    .unwrap();
    ann.send("ours", vec![turn(&clips[2], 15.0)]).unwrap();
    let page = |at, with_at, after| {
        let answer = ann.ask(Request::Read(Read {
            query: "variant.compare".to_owned(),
            input: json!({ "with": MAIN, "with_at": with_at }),
            place: Place::root(made),
            state: DocumentState::Confirmed,
            at,
            page: Some(Page { most: 2, after }),
        }));
        match answer {
            ServerMessage::Page { page, .. } => Ok(page),
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => panic!("{other:?}"),
        }
    };
    let first = page(None, None, None).unwrap();
    let versions = (ann.revision_of(made), ann.revision_of(MAIN));
    let against = first.against.unwrap();
    assert_eq!((first.revision, against.revision), versions);
    assert_eq!(against.variant, MAIN);
    ann.send_in(made, "more", vec![fade(&clips[2], 40.0)])
        .unwrap();
    ann.send("back", vec![turn(&clips[2], 0.0)]).unwrap();
    let rest = page(
        Some(first.revision),
        Some(against.revision),
        first.next.clone(),
    )
    .unwrap();
    assert_eq!(
        (rest.revision, rest.against),
        (first.revision, first.against)
    );
    let items: Vec<Difference> = serde_json::from_value(rest.items).unwrap();
    let told: Vec<_> = items
        .iter()
        .map(|one| (one.side, one.unit.object.to_string()))
        .collect();
    assert_eq!(told, [(Side::Ours, clips[2].clone())]);
    assert_eq!(rest.next, None);
    let never = page(None, Some(Revision(9_999)), None).unwrap_err();
    assert_eq!(never.reason.as_deref(), Some(reasons::REVISION_UNKNOWN));
    assert_eq!(never.field.as_deref(), Some("with_at"));
}

/// Принятое — одна запись того, кто принял, с названным источником. Отмена снимает её и не трогает чужого, а ветка снова
/// показывает эту работу как непринятую.
#[test]
fn accepted_work_is_one_entry_of_history() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = window.opacity(&clips[0]);
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    ann.send_in(made, "two", vec![turn(&clips[1], 15.0), mark(1.0)])
        .unwrap();
    window.send("own", vec![fade(&clips[1], 70.0)]).unwrap();
    ann.listen(&[Topic::Document]);
    let work = everything_of(made);
    let done = window.accept("accept", &work).unwrap();
    assert_eq!((done.from, done.into), (made, MAIN));
    assert_eq!(done.at, ann.revision_of(made));
    assert_eq!(done.receipt.revision, window.revision_of(MAIN));
    assert_eq!(done.receipt.created.len(), 1, "метка");
    assert_eq!(done.taken.len(), 3);
    assert_eq!(window.opacity(&clips[0]), 40.0);
    let news = ann.news();
    let EventBody::Edited {
        variant,
        from_variant,
        label,
        ..
    } = &news[0]
    else {
        panic!("ждали правки: {news:?}");
    };
    assert_eq!((*variant, *from_variant), (MAIN, Some(made)));
    assert_eq!(label, "variant.accept");
    let last = &ann.past(MAIN)[0];
    assert_eq!(last.from_variant, Some(made));
    assert_eq!(last.client, Some(window.id()));
    // Сравнивать больше нечего: осталась только своя перемена главной.
    assert_eq!(ann.compared(made), [change(Side::Ours, &clips[1], OPACITY)]);

    ann.send("later", vec![turn(&clips[2], 33.0)]).unwrap();
    window.undo_in(MAIN, "undo").unwrap();
    assert_eq!(window.opacity(&clips[0]), was);
    assert_eq!(window.opacity(&clips[1]), 70.0, "своя правка цела");
    assert_eq!(ann.look_in(MAIN, &clips[2])["rotation"], json!(33.0));
    let again: Vec<_> = ann.compared(made);
    let theirs = again.iter().filter(|(side, _, _)| *side == Side::Theirs);
    assert_eq!(theirs.count(), 3, "{again:?}");
    // Ветка своего не потеряла, а обновление родителем не приносит в неё удаления.
    let fresh = AcceptWork {
        into: Some(made),
        ..everything_of(MAIN)
    };
    ann.accept("refresh", &fresh).unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), 40.0);
    assert_eq!(ann.opacity_in(made, &clips[1]), 70.0);

    window.redo_in(MAIN, "redo").unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
    assert_eq!(ann.past(MAIN)[1].from_variant, Some(made));
    assert_eq!(ann.compared(made), []);
}

/// Дважды принятое не принимается: второй раз брать нечего.
#[test]
fn there_is_nothing_to_accept_twice() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    let work = everything_of(made);
    let nothing = code(ann.accept("early", &work));
    assert_eq!(nothing.1, reasons::VARIANT_NOTHING_TO_ACCEPT);
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    ann.accept("first", &work).unwrap();
    let nothing = code(ann.accept("second", &work));
    assert_eq!(nothing.1, reasons::VARIANT_NOTHING_TO_ACCEPT);
    // Дальше берут только новое.
    ann.send_in(made, "two", vec![turn(&clips[1], 15.0)])
        .unwrap();
    let done = ann.accept("third", &work).unwrap();
    assert_eq!(done.taken.len(), 1);
}

/// Поменяли одно и то же: ничего не затёрто, а в отказе названо, что, какое было, какое сейчас и какое хотели. Остальное
/// принимают без спорного.
#[test]
fn a_manual_edit_is_never_overwritten() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = ann.opacity(&clips[0]);
    let made = ann.branch("bright");
    let theirs = vec![fade(&clips[0], 40.0), turn(&clips[1], 15.0)];
    ann.send_in(made, "theirs", theirs).unwrap();
    window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
    let before = window.revision_of(MAIN);
    let refused = ann.accept("accept", &everything_of(made)).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Conflict);
    let [dispute] = refused.conflicts.as_slice() else {
        panic!("{refused:?}");
    };
    assert_eq!(dispute.object.to_string(), clips[0]);
    assert_eq!(dispute.part.as_deref(), Some(OPACITY));
    let value = |value: &Option<Value>| value.clone().unwrap()[OPACITY].clone();
    let told = [&dispute.base, &dispute.current, &dispute.proposed].map(value);
    assert_eq!(told, [json!(was), json!(60.0), json!(40.0)]);
    let changed = dispute.changed.clone().unwrap();
    assert_eq!(changed.by, Some(window.id()));
    assert_eq!(window.revision_of(MAIN), before);
    assert_eq!(window.opacity(&clips[0]), 60.0);

    let except = AcceptWork {
        choice: Choice::Except(vec![property(made, &clips[0], OPACITY)]),
        ..everything_of(made)
    };
    ann.accept("the rest", &except).unwrap();
    assert_eq!(window.opacity(&clips[0]), 60.0);
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(15.0));
    // Человек вернул прежнее число: от начала ветки главная здесь не отличается, и спорить не о чем.
    window.send("back", vec![fade(&clips[0], was)]).unwrap();
    assert_eq!(ann.compared(made)[0].0, Side::Theirs);
    ann.accept("now", &everything_of(made)).unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
}

/// Человек увидел спор и решил его в пользу ветки. Уступило ровно названное, ответ это говорит, а отмена возвращает.
#[test]
fn the_owner_may_settle_a_dispute_for_the_branch() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    let theirs = vec![fade(&clips[0], 40.0), turn(&clips[1], 15.0)];
    ann.send_in(made, "theirs", theirs).unwrap();
    let mine = vec![fade(&clips[0], 60.0), turn(&clips[0], 5.0)];
    window.send("mine", mine).unwrap();
    let settled = window.settling(made);
    assert_eq!(settled.prevails.len(), 1);
    // Право принимать — ещё не право решать за человека.
    let refused = code(ann.accept("not mine to say", &settled));
    let expected = (
        RefusalCode::Forbidden,
        reasons::VARIANT_NOT_YOUR_DISPUTE.to_owned(),
    );
    assert_eq!(refused, expected);
    assert_eq!(window.opacity(&clips[0]), 60.0);

    let done = window.accept("settle", &settled).unwrap();
    let overruled: Vec<_> = done
        .overruled
        .iter()
        .map(|one| one.part.as_deref())
        .collect();
    assert_eq!(overruled, [Some(OPACITY)]);
    let look = ann.look_in(MAIN, &clips[0]);
    assert_eq!(
        (&look["opacity"], &look["rotation"]),
        (&json!(40.0), &json!(5.0))
    );
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(15.0));
    let own = change(Side::Ours, &clips[0], ROTATION);
    assert_eq!(ann.compared(made), [own]);
    window.undo_in(MAIN, "no").unwrap();
    assert_eq!(window.opacity(&clips[0]), 60.0);
    assert_eq!(ann.compared(made)[0].0, Side::Dispute);

    // В своей ветке хозяин решает сам: берёт свежее из главной поверх своего.
    let seen = ann.compare_whole(made);
    let fresh = AcceptWork {
        into: Some(made),
        prevails: vec![property(MAIN, &clips[0], OPACITY)],
        at: seen.ours.revision,
        into_at: Some(seen.theirs.revision),
        ..everything_of(MAIN)
    };
    ann.accept("refresh", &fresh).unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), 60.0);
}

/// Спор решили, а пока принимали, главную поправили ещё раз. Этой правки человек не видел, и решать за него ядро не берётся: спор снова на
/// столе, а правка цела. То же, если она вышла до самой просьбы, но после сравнения.
#[test]
fn a_settled_dispute_does_not_cover_what_nobody_saw() {
    for is_racing in [true, false] {
        let table = table();
        let (ann, window, clips) = (&table.ann, &table.window, &table.clips);
        let made = ann.branch("bright");
        ann.send_in(made, "theirs", vec![fade(&clips[0], 40.0)])
            .unwrap();
        window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
        let settled = window.settling(made);
        let meanwhile = || ann.send("late", vec![fade(&clips[0], 80.0)]).unwrap();
        let refused = if is_racing {
            std::thread::scope(|threads| {
                let (clock, client) = (table.desk.clock.clone(), window.clone());
                let running = threads.spawn(move || {
                    clock.stop_me_before_entry(2);
                    client.accept("settle", &settled)
                });
                let stopped = table.desk.clock.wait_until_stopped();
                meanwhile();
                drop(stopped);
                running.join().unwrap()
            })
        } else {
            meanwhile();
            window.accept("settle", &settled)
        };
        assert_eq!(window.opacity(&clips[0]), 80.0, "{refused:?}");
        assert_eq!(code(refused).0, RefusalCode::Conflict);
        assert_eq!(ann.compared(made)[0].0, Side::Dispute);
        // Посмотрели ещё раз и решили заново — теперь о том, что стоит.
        window.accept("again", &window.settling(made)).unwrap();
        assert_eq!(window.opacity(&clips[0]), 40.0);
    }
}

/// Решили спор, а главную тем временем вернули к тому, что было до ветки. Спорить стало не с чем, но и решали не об этом: этого человек не
/// видел. Поменяли туда и обратно — перед ним то же самое, и решение в силе.
#[test]
fn a_settled_dispute_does_not_outlive_what_was_seen() {
    let Table {
        ann, window, clips, ..
    } = table();
    let was = window.opacity(&clips[0]);
    let made = ann.branch("bright");
    ann.send_in(made, "theirs", vec![fade(&clips[0], 40.0)])
        .unwrap();
    window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
    let settled = window.settling(made);
    ann.send("back", vec![fade(&clips[0], was)]).unwrap();
    let refused = window.accept("settle", &settled);
    assert_eq!(window.opacity(&clips[0]), was, "{refused:?}");
    let conflict = refused.unwrap_err();
    assert_eq!(conflict.code, RefusalCode::Conflict);
    assert_eq!(conflict.conflicts.len(), 1);
    assert_eq!(conflict.conflicts[0].part.as_deref(), Some(OPACITY));
    ann.send("as it was", vec![fade(&clips[0], 60.0)]).unwrap();
    window.accept("now", &settled).unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
}

/// Из двух споров решили один, а второй ушёл сам: в главной вернули как было. О нём никто и не решал, поэтому решение первого в силе.
#[test]
fn a_dispute_that_went_away_does_not_spoil_the_settled_one() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    let both = |opacity, angle| vec![fade(&clips[0], opacity), turn(&clips[0], angle)];
    ann.send_in(made, "theirs", both(40.0, 10.0)).unwrap();
    window.send("mine", both(60.0, 20.0)).unwrap();
    let mut settled = window.settling(made);
    let is_opacity =
        |pick: &Pick| matches!(pick, Pick::Part(unit) if unit.part.as_deref() == Some(OPACITY));
    settled.prevails.retain(is_opacity);
    assert_eq!(settled.prevails.len(), 1);
    let refused = window.accept("both", &settled).unwrap_err();
    assert_eq!(refused.conflicts.len(), 1);
    assert_eq!(refused.conflicts[0].part.as_deref(), Some(ROTATION));
    window.send("back", vec![turn(&clips[0], 0.0)]).unwrap();
    window.accept("now", &settled).unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
}

/// Решать не глядя нельзя: без обеих сравнённых версий ядро не знает, о чём решили. Поправили тем временем другое — решение в силе.
#[test]
fn a_settled_dispute_names_what_was_seen() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "theirs", vec![fade(&clips[0], 40.0)])
        .unwrap();
    window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
    let settled = window.settling(made);
    let blind = AcceptWork {
        into_at: None,
        ..settled.clone()
    };
    let refused = window.accept("blind", &blind).unwrap_err();
    let reason = refused.reason.as_deref();
    assert_eq!(reason, Some(reasons::VARIANT_DECIDED_UNSEEN));
    assert_eq!(refused.field.as_deref(), Some("into_at"));
    let late = vec![turn(&clips[0], 5.0), fade(&clips[1], 30.0)];
    ann.send("beside", late).unwrap();
    window.accept("settle", &settled).unwrap();
    assert_eq!(window.opacity(&clips[0]), 40.0);
    assert_eq!(ann.look_in(MAIN, &clips[0])["rotation"], json!(5.0));
}

/// Решили убрать клип, как убрали его в ветке, а в главной его тем временем поправили: с клипом пропала бы правка, которой никто не
/// видел.
#[test]
fn a_decision_to_remove_does_not_cover_later_work() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("shorter");
    let gone = command("clip.delete", json!({ "clips": [clips[0]] }));
    ann.send_in(made, "gone", vec![gone]).unwrap();
    window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
    let settled = window.settling(made);
    ann.send("late", vec![turn(&clips[0], 5.0)]).unwrap();
    let refused = code(window.accept("settle", &settled));
    assert_eq!(refused.0, RefusalCode::Conflict);
    assert_eq!(ann.look_in(MAIN, &clips[0])["rotation"], json!(5.0));
    window.accept("again", &window.settling(made)).unwrap();
    let clip = ann.read_in(MAIN, "object.get", json!({ "object": clips[0] }));
    assert!(clip.is_err(), "{clip:?}");
}

/// Берут один объект или одно свойство. То, без чего взятое не живёт, приходит с ним и названо.
#[test]
fn a_part_comes_with_what_it_needs() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    let many = vec![
        fade(&clips[0], 40.0),
        turn(&clips[0], 15.0),
        turn(&clips[1], 25.0),
    ];
    ann.send_in(made, "many", many).unwrap();
    let one = only(made, vec![property(made, &clips[0], ROTATION)]);
    let done = ann.accept("one", &one).unwrap();
    assert_eq!(done.taken.len(), 1);
    assert_eq!(ann.look_in(MAIN, &clips[0])["rotation"], json!(15.0));
    assert_ne!(ann.opacity(&clips[0]), 40.0);
    let rest = only(made, vec![object(&clips[0])]);
    ann.accept("the clip", &rest).unwrap();
    assert_eq!(ann.opacity(&clips[0]), 40.0);
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(0.0));

    // Клип в новом составном без самого составного не живёт.
    let fold = command("graphic.fold", json!({ "clips": [clips[2]] }));
    ann.send_in(made, "fold", vec![fold]).unwrap();
    let part = only(made, vec![object(&clips[2])]);
    let done = ann.accept("folded", &part).unwrap();
    assert!(!done.pulled.is_empty(), "{done:?}");
    assert!(done.pulled.iter().all(|own| own.with.is_some()), "{done:?}");
}

#[test]
fn what_was_not_changed_cannot_be_taken() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let refuse = |key, picks| ann.accept(key, &only(made, picks)).unwrap_err();
    let refused = refuse("a", vec![object(&clips[1])]);
    let reason = refused.reason.as_deref();
    assert_eq!(reason, Some(reasons::VARIANT_PICK_NOT_CHANGED));
    assert_eq!(refused.object.unwrap().to_string(), clips[1]);
    let refused = refuse("b", vec![property(made, &clips[0], ROTATION)]);
    let reason = refused.reason.as_deref();
    assert_eq!(reason, Some(reasons::VARIANT_PICK_NOT_CHANGED));
    assert_eq!(refused.details["part"], json!(ROTATION));
    let refused = refuse("c", vec![property(made, &clips[0], "no.such.part")]);
    assert_eq!(refused.code, RefusalCode::Malformed);
    let refused = refuse("d", vec![property(VariantId(9), &clips[0], OPACITY)]);
    let reason = refused.reason.as_deref();
    assert_eq!(reason, Some(reasons::VARIANT_NOT_FOUND));
}

/// Проба говорит то же, что сказала бы сама просьба, и ничего не меняет. Ключа она не занимает.
#[test]
fn a_trial_changes_nothing() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let was = (ann.revision(), ann.opacity(&clips[0]));
    let trial = AcceptWork {
        mode: EditMode::DryRun,
        ..everything_of(made)
    };
    let told = ann.accept("accept", &trial).unwrap();
    assert_eq!(told.receipt.mode, EditMode::DryRun);
    assert_eq!((ann.revision(), ann.opacity(&clips[0])), was);
    let done = ann.accept("accept", &everything_of(made)).unwrap();
    assert_eq!(done.taken, told.taken);
    assert_eq!(done.receipt.touched, told.receipt.touched);
}

/// Решали, глядя на одну версию ветки, а принять успели раньше: принятое не выглядит удалённым.
#[test]
fn an_old_version_of_a_branch_is_not_taken_backwards() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    let first = ann
        .send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap()
        .revision;
    ann.send_in(made, "two", vec![turn(&clips[1], 15.0)])
        .unwrap();
    let seen = AcceptWork {
        at: first,
        ..everything_of(made)
    };
    // Взяли ровно то, что было в названной версии.
    let done = ann.accept("seen", &seen).unwrap();
    assert_eq!(done.at, first);
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(0.0));
    ann.accept("all", &everything_of(made)).unwrap();
    let late = ann.accept("late", &seen).unwrap_err();
    let reason = late.reason.as_deref();
    assert_eq!(reason, Some(reasons::VARIANT_WORK_MOVED_ON));
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(15.0));
}

/// Ветка от ветки, её приём в родителя и дальше — в главную. Через голову родителя не принимают.
#[test]
fn work_climbs_one_step_at_a_time() {
    let Table { ann, clips, .. } = table();
    let parent = ann.branch("parent");
    let input = json!({ "name": "child", "parent": parent });
    let child = ann.make_as("child", input).unwrap().id;
    ann.send_in(child, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let over = AcceptWork {
        into: Some(MAIN),
        ..everything_of(child)
    };
    let refused = code(ann.accept("over", &over));
    assert_eq!(refused.1, reasons::VARIANT_NOT_RELATED);
    let refused = code(ann.accept("main", &everything_of(MAIN)));
    assert_eq!(refused.1, reasons::VARIANT_NOT_RELATED);
    ann.accept("up", &everything_of(child)).unwrap();
    assert_eq!(ann.opacity_in(parent, &clips[0]), 40.0);
    ann.accept("and up", &everything_of(parent)).unwrap();
    assert_eq!(ann.opacity(&clips[0]), 40.0);
    // Дальше отменяют в главной, и это касается только её начала.
    ann.undo_in(MAIN, "undo").unwrap();
    assert_eq!(ann.compared(child), []);
    assert_eq!(
        ann.compared(parent),
        [change(Side::Theirs, &clips[0], OPACITY)]
    );
}

/// После первого принятия было второе. Отменили первое — из начала ушло только оно.
#[test]
fn undoing_an_earlier_acceptance_keeps_the_later_one() {
    let Table {
        ann, window, clips, ..
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    ann.accept("first", &everything_of(made)).unwrap();
    ann.send_in(made, "two", vec![turn(&clips[1], 15.0)])
        .unwrap();
    window.accept("second", &everything_of(made)).unwrap();
    // Ветка ушла дальше и в том, что уже принято.
    ann.send_in(made, "three", vec![turn(&clips[1], 20.0)])
        .unwrap();
    ann.undo_in(MAIN, "undo").unwrap();
    assert_eq!(
        ann.compared(made),
        [
            change(Side::Theirs, &clips[0], OPACITY),
            change(Side::Theirs, &clips[1], ROTATION),
        ]
    );
    ann.accept("again", &everything_of(made)).unwrap();
    assert_eq!(ann.opacity(&clips[0]), 40.0);
    assert_eq!(ann.look_in(MAIN, &clips[1])["rotation"], json!(20.0));
}

/// Ответ пропал вместе со связью. Повтор после возвращения и после десятка чужих правок получает его же.
#[test]
fn an_acceptance_whose_answer_was_lost_is_done_once() {
    let Table {
        desk,
        ann,
        window,
        clips,
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let work = everything_of(made);
    let lost = ann.accept("accept", &work).unwrap();
    desk.session.disconnect(ann.link);
    window.send("mine", vec![fade(&clips[0], 60.0)]).unwrap();
    let back = ann.returns("ann");
    let again = back.accept("accept", &work).unwrap();
    assert_eq!(again.receipt.revision, lost.receipt.revision);
    assert!(again.receipt.repeated);
    assert_eq!(window.opacity(&clips[0]), 60.0, "ручная правка цела");
    let other = only(made, vec![object(&clips[0])]);
    let refused = code(back.accept("accept", &other));
    assert_eq!(refused.0, RefusalCode::OperationMismatch);
}

/// Пока работу готовили, обе ветки ушли вперёд. Итог сведён с тем, что в главной теперь, а не с тем, что было.
#[test]
fn a_late_acceptance_is_prepared_again() {
    let Table {
        desk,
        ann,
        window,
        clips,
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            // Повтор, снимки, выпуск: останавливаемся перед выпуском.
            let work = client.looked(everything_of(made));
            clock.stop_me_before_entry(3);
            client.accept("accept", &work)
        });
        let stopped = desk.clock.wait_until_stopped();
        window
            .send("meanwhile", vec![turn(&clips[0], 12.0)])
            .unwrap();
        drop(stopped);
        running.join().unwrap().unwrap();
    });
    let look = ann.look_in(MAIN, &clips[0]);
    assert_eq!(
        (&look["opacity"], &look["rotation"]),
        (&json!(40.0), &json!(12.0))
    );
}

/// Программа заканчивает, и последняя запись вот-вот начнётся. Ни принять, ни отменить, ни завести ветку чужому клиенту уже не дают: на что
/// ответили бы «готово», в файл не попало бы. То же с приёмом, который начали раньше. Владелец работает и дальше.
#[test]
fn an_ending_program_takes_no_more_work_with_branches_from_clients() {
    let Table {
        desk,
        ann,
        window,
        clips,
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    // Повтор обязан прийти тем же, с той же названной версией.
    let first = ann.looked(everything_of(made));
    let before = ann.accept("before", &first).unwrap();
    ann.send_in(made, "two", vec![turn(&clips[1], 12.0)])
        .unwrap();
    let stood = window.revision_of(MAIN);
    let told = (
        RefusalCode::Unavailable,
        reasons::SESSION_CLOSING.to_owned(),
    );
    let edit = (MAIN, before.receipt.revision);
    // Всё уже посчитано, осталось выпустить.
    for is_acceptance in [true, false] {
        let refused = std::thread::scope(|threads| {
            let (clock, client) = (desk.clock.clone(), ann.clone());
            let running = threads.spawn(move || {
                let work = client.looked(everything_of(made));
                clock.stop_me_before_entry(3);
                if is_acceptance {
                    code(client.accept("late accept", &work))
                } else {
                    code(client.revert("late revert", edit, Reach::ThisEdit))
                }
            });
            let stopped = desk.clock.wait_until_stopped();
            desk.host.refuse_edits(NoEdits::Ending);
            drop(stopped);
            running.join().unwrap()
        });
        assert_eq!(refused, told);
        desk.host.accept_edits(NoEdits::Ending);
    }
    desk.host.refuse_edits(NoEdits::Ending);
    let rename = json!({ "variant": made, "name": "dark", "at": window.revision_of(made) });
    let refused = [
        code(ann.accept("accept", &everything_of(made))),
        code(ann.revert("revert", edit, Reach::ThisEdit)),
        code(ann.make("make", "another")),
        code(ann.act("rename", "variant.rename", rename.clone())),
        code(ann.choose("choose", made)),
        code(ann.drop_branch("drop", made)),
    ];
    assert_eq!(refused, [(); 6].map(|()| told.clone()));
    assert_eq!(window.revision_of(MAIN), stood);
    assert_eq!(window.list().len(), 2);
    let again = ann.accept("before", &first).unwrap();
    assert!(again.receipt.repeated, "сделанное раньше сделано");
    window.accept("owner's", &everything_of(made)).unwrap();
    // Окно всё-таки осталось.
    desk.host.accept_edits(NoEdits::Ending);
    ann.act("rename again", "variant.rename", rename).unwrap();
}

/// Клиент вернулся и повторил просьбу, а прежняя ещё готовится. Первой успела одна, и вторая отвечает тем же, а не отказом
/// «принимать нечего».
#[test]
fn two_same_acceptances_at_once_are_one() {
    let Table {
        desk, ann, clips, ..
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    let (first, second) = std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            let work = client.looked(everything_of(made));
            clock.stop_me_before_entry(3);
            client.accept("accept", &work)
        });
        let stopped = desk.clock.wait_until_stopped();
        let second = ann.accept("accept", &everything_of(made)).unwrap();
        drop(stopped);
        (running.join().unwrap().unwrap(), second)
    });
    assert_eq!(first.receipt.revision, second.receipt.revision);
    assert_eq!(
        (first.receipt.repeated, second.receipt.repeated),
        (true, false)
    );
    assert_eq!(ann.past(MAIN).len(), 1);
}

/// Пока работу готовили, ветка сама взяла свежее из главной. Главная не менялась, а начало ветки — да: забытое, оно выдало бы
/// взятое за новую работу, и следующая правка человека спорила бы с ним.
#[test]
fn an_acceptance_notices_that_the_branch_was_refreshed() {
    let Table {
        desk,
        ann,
        window,
        clips,
    } = table();
    let made = ann.branch("bright");
    ann.send_in(made, "one", vec![fade(&clips[0], 40.0)])
        .unwrap();
    window.send("own", vec![turn(&clips[0], 12.0)]).unwrap();
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            let work = client.looked(everything_of(made));
            clock.stop_me_before_entry(3);
            client.accept("accept", &work)
        });
        let stopped = desk.clock.wait_until_stopped();
        let fresh = AcceptWork {
            into: Some(made),
            ..everything_of(MAIN)
        };
        window.accept("refresh", &fresh).unwrap();
        drop(stopped);
        // Названная версия старше того, что в ветку с тех пор приняли: смотреть надо заново.
        let refused = running.join().unwrap().unwrap_err();
        let reason = refused.reason.as_deref();
        assert_eq!(reason, Some(reasons::VARIANT_WORK_MOVED_ON));
    });
    ann.accept("looked again", &everything_of(made)).unwrap();
    assert_eq!(ann.compared(made), []);
    window.send("again", vec![turn(&clips[0], 20.0)]).unwrap();
    assert_eq!(
        ann.compared(made),
        [change(Side::Ours, &clips[0], ROTATION)]
    );
}

/// Правка ветки не мешает правке главной и не ждёт её: номера версий общие, а давность у каждой своя.
#[test]
fn a_quiet_branch_is_never_too_old() {
    let Table { ann, clips, .. } = table();
    let made = ann.branch("bright");
    let seen = ann.revision_of(made);
    for at in 0..20 {
        let opacity = f64::from(at + 1);
        ann.send(&format!("busy {at}"), vec![fade(&clips[0], opacity)])
            .unwrap();
    }
    let quiet = package_in(made, "quiet", seen, vec![fade(&clips[0], 99.0)]);
    ann.edit(quiet).unwrap();
    assert_eq!(ann.opacity_in(made, &clips[0]), 99.0);
}
