//! Правка чужого клиента от просьбы до квитанции: через настоящую сессию и настоящий документ.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    desk::{Client, Desk, MAIN, clips, command, everything, fade, mark, package, turn},
    grant,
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

/// Квитанция говорит, что вышло, документ это показывает, а остальные узнают из события с той же версией.
#[test]
fn an_edit_is_seen_by_everyone() {
    let (desk, ann, bob, clips) = two();
    bob.listen(&[Topic::Document]);
    let before = desk.revision();
    let receipt = ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    assert_eq!(receipt.revision, Revision(before.0 + 1));
    assert_eq!(receipt.touched[0].object.to_string(), clips[0]);
    assert_eq!(receipt.touched[0].properties, ["look.opacity"]);
    assert_eq!(bob.opacity(&clips[0]), 40.0);
    let heard = bob.hear();
    let [edited, unsaved] = heard.events.as_slice() else {
        panic!("ждали правки и «не сохранено»: {heard:?}");
    };
    assert_eq!(edited.client, Some(ann.id()));
    assert_eq!(edited.operation, Some(common::operation("fade")));
    let EventBody::Edited {
        revision,
        label,
        touched,
        ..
    } = &edited.body
    else {
        panic!("{edited:?}");
    };
    assert_eq!((*revision, touched), (receipt.revision, &receipt.touched));
    assert_eq!(label, "clip.set_look");
    assert!(
        matches!(unsaved.body, EventBody::Unsaved { revision, .. } if revision == receipt.revision)
    );
}

/// Двое правят разное от одной и той же версии: сошлись обе правки.
#[test]
fn different_parts_meet_without_a_dispute() {
    let (desk, ann, bob, clips) = two();
    let seen = desk.revision();
    ann.edit(package("ann", seen, vec![fade(&clips[0], 40.0)]))
        .unwrap();
    bob.edit(package("bob", seen, vec![turn(&clips[0], 30.0)]))
        .unwrap();
    let look = ann
        .read("object.get", json!({ "object": clips[0] }))
        .unwrap()
        .items["look"]
        .clone();
    assert_eq!(
        (&look["opacity"], &look["rotation"]),
        (&json!(40.0), &json!(30.0))
    );
}

/// Двое правят одно и то же. Второй узнаёт, о какой части речь, что там было, что сейчас, чего хотел он сам и чья это работа.
#[test]
fn a_dispute_tells_the_part_the_values_and_the_author() {
    let (desk, ann, bob, clips) = two();
    let seen = desk.revision();
    let was = ann.opacity(&clips[0]);
    let first = ann
        .edit(package("first", seen, vec![fade(&clips[0], 40.0)]))
        .unwrap();
    let refusal = bob
        .edit(package("second", seen, vec![fade(&clips[0], 70.0)]))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let [dispute] = refusal.conflicts.as_slice() else {
        panic!("{refusal:?}");
    };
    assert_eq!(dispute.object.to_string(), clips[0]);
    assert_eq!(dispute.part.as_deref(), Some("look.opacity"));
    assert_eq!(dispute.why, Dispute::Written);
    let value = |value: &Option<Value>| value.as_ref().unwrap()["look.opacity"].as_f64().unwrap();
    assert_eq!(
        [&dispute.base, &dispute.current, &dispute.proposed].map(value),
        [was, 40.0, 70.0]
    );
    let changed = dispute.changed.clone().unwrap();
    assert_eq!(changed.at, first.revision);
    assert_eq!(changed.by, Some(ann.id()));
    assert_eq!(changed.operation, Some(common::operation("first")));
    assert_eq!(desk.revision(), first.revision, "документ не тронут");
    assert_eq!(bob.opacity(&clips[0]), 40.0);
}

/// Спор о тексте: у кого права на содержимое нет, тот узнаёт о споре, но самого текста в нём не увидит.
#[test]
fn a_dispute_hides_words_from_who_may_not_read_them() {
    let (desk, ann, _, _) = two();
    let blind = desk.join(
        "blind",
        [Right::ReadProject, Right::EditDirectly]
            .map(common::allow)
            .to_vec(),
    );
    let list = ann
        .read("clip.list", json!({ "kind": "text" }))
        .unwrap()
        .items;
    let title = list[0]["clip"].as_str().unwrap().to_owned();
    let write = |text: &str| command("title.write", json!({ "clip": title, "text": text }));
    let seen = desk.revision();
    ann.edit(package("ann", seen, vec![write("Secret word")]))
        .unwrap();
    let refusal = blind
        .edit(package("blind", seen, vec![write("Mine")]))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let text = serde_json::to_string(&refusal).unwrap();
    assert!(!text.contains("Secret"), "{text}");
    assert!(text.contains("$hidden"), "скрытое названо скрытым: {text}");
    let page = blind
        .read("object.get", json!({ "object": title }))
        .unwrap();
    assert!(!page.items.to_string().contains("Secret"));
}

/// Клиент назвал основание решения, и другой его изменил. Без него та же правка прошла бы.
#[test]
fn a_named_reason_of_a_decision_is_watched() {
    let (desk, ann, bob, clips) = two();
    let seen = desk.revision();
    ann.edit(package("ann", seen, vec![turn(&clips[1], 5.0)]))
        .unwrap();
    let relying = |part: &str, key: &str| Edit {
        reads: vec![Unit {
            object: clips[1].parse().unwrap(),
            place: Place::root(MAIN),
            part: Some(part.to_owned()),
        }],
        ..package(key, seen, vec![fade(&clips[0], 40.0)])
    };
    let refusal = bob.edit(relying("look.rotation", "relies")).unwrap_err();
    assert_eq!(refusal.conflicts[0].why, Dispute::Read);
    let wrong = bob.edit(relying("look.colour", "wrong")).unwrap_err();
    assert_eq!(wrong.field.as_deref(), Some("reads[0].part"));
    bob.edit(relying("look.opacity", "other part")).unwrap();
}

/// Пробный прогон говорит то же, что сделала бы правка, но ничего не меняет, а созданное зовёт именем, которое никому не
/// достанется. Ключа он не занимает.
#[test]
fn a_dry_run_changes_nothing_and_promises_no_numbers() {
    let (desk, ann, bob, _) = two();
    bob.listen(&[Topic::Document]);
    let seen = desk.revision();
    let edit = package("mark", seen, vec![mark(1.25), mark(1.75)]);
    let dry = Edit {
        mode: EditMode::DryRun,
        ..edit.clone()
    };
    for _ in 0..2 {
        let tried = ann.edit(dry.clone()).unwrap();
        assert_eq!((tried.mode, tried.revision), (EditMode::DryRun, seen));
        let names: Vec<_> = tried
            .created
            .iter()
            .map(|one| one.object.to_string())
            .collect();
        assert_eq!(names, ["marker:new-1", "marker:new-2"]);
        assert_eq!(tried.touched.len(), 2);
    }
    assert_eq!(desk.revision(), seen);
    assert_eq!(bob.news(), []);
    // Пока ann думала, номер занял bob. Её правка всё равно выходит, и номера в ней уже настоящие.
    let first = bob.send("bob", vec![mark(0.25)]).unwrap();
    let done = ann.edit(edit).unwrap();
    assert!(!done.repeated);
    let numbers = |receipt: &Receipt| -> Vec<String> {
        receipt
            .created
            .iter()
            .map(|one| one.object.to_string())
            .collect()
    };
    assert!(numbers(&done).iter().all(|name| !name.contains("new-")));
    assert!(
        numbers(&first)
            .iter()
            .all(|name| !numbers(&done).contains(name))
    );
}

/// Отказ называет команду, поле и причину, документ остаётся прежним, а рядом стоящая команда не проходит наполовину.
#[test]
fn a_refused_package_leaves_no_trace() {
    let (desk, ann, bob, clips) = two();
    bob.listen(&[Topic::Document, Topic::Clients]);
    let seen = desk.revision();
    let commands = vec![fade(&clips[0], 40.0), fade("clip:99999", 40.0)];
    let refusal = ann.send("half", commands).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NotFound);
    assert_eq!(refusal.command, Some(1));
    assert_eq!(desk.revision(), seen);
    assert_ne!(bob.opacity(&clips[0]), 40.0);
    assert_eq!(bob.news(), [], "чужих отказов не показывают");
}

/// Место и версия, которых нет, — понятные отказы, а не правка в первом попавшемся месте.
#[test]
fn a_wrong_address_is_refused_by_its_name() {
    let (desk, ann, _, clips) = two();
    let now = desk.revision();
    let commands = || vec![fade(&clips[0], 40.0)];
    let other_variant = Edit {
        place: Place::root(VariantId(2)),
        ..package("variant", now, commands())
    };
    let of_future = package("future", Revision(now.0 + 5), commands());
    let gone = Edit {
        place: Place {
            sequence: Sequence::Compound(777),
            ..Place::root(MAIN)
        },
        ..package("montage", now, commands())
    };
    let too_many = package("many", now, vec![mark(0.5); 101]);
    for (edit, reason) in [
        (other_variant, reasons::VARIANT_NOT_FOUND),
        (of_future, reasons::REVISION_UNKNOWN),
        (gone, "place.sequence_gone"),
        (too_many, reasons::TOO_MANY_COMMANDS),
    ] {
        assert_eq!(code(ann.edit(edit)).1, reason);
    }
    assert_eq!(desk.revision(), now);
}

/// Версию, от которой правят, уже забыли. Клиенту говорят перечитать, а не принимают правку вслепую.
#[test]
fn a_forgotten_version_asks_to_read_again() {
    let mut settings = common::desk::settings();
    settings.history.states = std::num::NonZeroUsize::new(3).unwrap();
    let desk = Desk::with(
        common::desk::film(),
        settings,
        std::sync::Arc::new(NothingHere),
    );
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    let seen = desk.revision();
    for step in 0..8 {
        let edit = vec![turn(&clips[1], f64::from(step))];
        ann.send(&format!("turn-{step}"), edit).unwrap();
    }
    let refusal = bob
        .edit(package("late", seen, vec![fade(&clips[0], 40.0)]))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    assert_eq!(refusal.reason.as_deref(), Some(reasons::REVISION_FORGOTTEN));
    assert_eq!(refusal.details["revision"], json!(desk.revision().0));
    bob.send("fresh", vec![fade(&clips[0], 40.0)]).unwrap();
}

/// Право отозвали, пока правку готовили. В документ она не попала.
#[test]
fn a_right_lost_halfway_stops_the_edit() {
    let (desk, ann, _, clips) = two();
    let seen = desk.revision();
    let edit = package("late", seen, vec![fade(&clips[0], 40.0)]);
    std::thread::scope(|threads| {
        let (clock, ann) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            // Третий вход — выпуск: права проверены, правка готова.
            clock.stop_me_before_entry(3);
            ann.edit(edit)
        });
        let stopped = desk.clock.wait_until_stopped();
        let reads = vec![common::allow(Right::ReadProject)];
        desk.session
            .set_rights(
                desk.window,
                &common::connector("ann"),
                common::rights(reads),
            )
            .unwrap();
        drop(stopped);
        let refusal = running.join().unwrap().unwrap_err();
        assert_eq!(refusal.code, RefusalCode::Forbidden);
        assert_eq!(refusal.missing_right, Some(Right::EditDirectly));
    });
    assert_eq!(desk.revision(), seen);
}

/// Документ уходит вперёд каждый раз, пока правку готовят. Ядро готовит её заново, но не вечно: дальше честное «занято», и ту
/// же просьбу можно прислать ещё раз.
#[test]
fn an_edit_that_never_catches_up_says_so() {
    let mut settings = common::desk::settings();
    settings.session.attempts = std::num::NonZeroU32::new(2).unwrap();
    let desk = Desk::with(
        common::desk::film(),
        settings,
        std::sync::Arc::new(NothingHere),
    );
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let clips = clips(&desk.document());
    let edit = package("slow", desk.revision(), vec![fade(&clips[0], 40.0)]);
    std::thread::scope(|threads| {
        let (clock, client, slow) = (desk.clock.clone(), ann.clone(), edit.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            let first = client.edit(slow.clone());
            (first, client.edit(slow))
        });
        for step in 0..2 {
            let stopped = desk.clock.wait_until_stopped();
            bob.send(
                &format!("fast-{step}"),
                vec![turn(&clips[1], f64::from(step) + 1.0)],
            )
            .unwrap();
            // Следующая остановка — перед следующим выпуском.
            if step == 0 {
                stopped.go_until_entry(1);
            } else {
                drop(stopped);
            }
        }
        let (first, second) = running.join().unwrap();
        let refusal = first.unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reasons::DOCUMENT_MOVES_ON));
        assert!(refusal.may_retry());
        assert!(!second.unwrap().repeated);
    });
    assert_eq!(bob.opacity(&clips[0]), 40.0);
}

/// Пакету нужен файл с диска. Право выдано на одну папку: из другой файл не взять, а отказ говорит почему.
#[test]
fn a_file_is_taken_only_from_an_open_folder() {
    let folder = tempfile_folder();
    let open = folder.join("open");
    let closed = folder.join("closed");
    for folder in [&open, &closed] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("a.mp4"), b"film").unwrap();
    }
    let desk = Desk::new();
    let mut files = grant(Right::ReadFiles, Decision::Allow);
    files.scope.folders = vec![open.display().to_string()];
    let mut grants = everything();
    grants.retain(|grant| grant.right != Right::ReadFiles);
    grants.push(files);
    let ann = desk.join("ann", grants);
    let add = |folder: &std::path::Path| {
        let path = folder.join("a.mp4").display().to_string();
        let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
        vec![command("media.add", json!({ "file": file }))]
    };
    let refusal = ann.send("closed", add(&closed)).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    assert_eq!(refusal.reason.as_deref(), Some(reasons::OUTSIDE_FOLDERS));
    ann.send("open", add(&open)).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
}

fn tempfile_folder() -> std::path::PathBuf {
    let name = format!("fasticreator-kernel-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder.canonicalize().unwrap()
}

/// Программа заканчивает: ни правка, ни отмена, ни начатый раньше жест чужого клиента в документ уже не попадут, и сказано об этом
/// прямо. Владелец правит и дальше, а на сделанное раньше повтор отвечает квитанцией.
#[test]
fn an_ending_program_takes_no_more_edits_of_clients() {
    let (desk, ann, bob, clips) = two();
    let before = ann.send("before", vec![mark(0.25)]).unwrap();
    let again = package("before", Revision(before.revision.0 - 1), vec![mark(0.25)]);
    bob.begin(1).unwrap();
    bob.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    desk.host.refuse_edits(NoEdits::Ending);
    let refused = [
        ann.send("edit", vec![mark(0.5)]),
        ann.undo("undo", before.revision),
        bob.commit(1, 1, "commit"),
    ];
    for refused in refused {
        let told = (
            RefusalCode::Unavailable,
            reasons::SESSION_CLOSING.to_owned(),
        );
        assert_eq!(code(refused), told);
    }
    assert_eq!(desk.revision(), before.revision);
    assert!(ann.edit(again).unwrap().repeated);
    desk.owner().send("own", vec![mark(0.75)]).unwrap();
    // Человек ещё и открывал другой проект. Причины независимы: ушла одна — действует другая, и просьбу велят повторить.
    desk.host.refuse_edits(NoEdits::Parting);
    desk.host.accept_edits(NoEdits::Ending);
    let after = || ann.send("after", vec![mark(1.0)]);
    let told = (RefusalCode::Busy, reasons::WINDOW_BUSY.to_owned());
    assert_eq!(code(after()), told);
    desk.host.accept_edits(NoEdits::Parting);
    // Та же просьба под тем же ключом: отказ «повторить» ключа не занял.
    after().unwrap();
}
