//! Предел отданных байт: счёт один на коннектор и переживает всё, что владелец делает с выдачей.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn at_most(bytes: u64, right: Right, decision: Decision) -> Grant {
    let mut capped = grant(right, decision);
    capped.scope.most_bytes = Some(bytes);
    capped
}

fn sound(bytes: u64) -> Vec<Grant> {
    vec![at_most(bytes, Right::ReadSound, Decision::Allow)]
}

fn send(hub: &mut Hub, link: Link, bytes: u64) -> Result<(), Refusal> {
    let need = Need::new(Right::ReadSound).sending(bytes);
    hub.authorize(link, &need, at(1)).map(drop)
}

fn spent() -> (RefusalCode, String) {
    (RefusalCode::Forbidden, reasons::BYTES_SPENT.to_owned())
}

#[test]
fn changing_the_grant_does_not_start_the_count_again() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "listener", sound(100), at(0));
    let set = |hub: &mut Hub, grants| {
        hub.set_rights(owner, &connector("listener"), rights(grants), at(1))
            .unwrap();
    };
    send(&mut hub, link, 100).unwrap();
    assert_eq!(code(send(&mut hub, link, 1)), spent());

    set(&mut hub, sound(50));
    assert_eq!(code(send(&mut hub, link, 1)), spent(), "предел убавили");
    let mut brief = sound(100);
    brief[0].scope.until = Some(START + 10);
    set(&mut hub, brief);
    assert_eq!(code(send(&mut hub, link, 1)), spent(), "назначили срок");
    set(&mut hub, Vec::new());
    set(&mut hub, sound(100));
    assert_eq!(code(send(&mut hub, link, 1)), spent(), "забрали и вернули");
    set(
        &mut hub,
        vec![at_most(100, Right::ReadSound, Decision::Ask)],
    );
    assert_eq!(code(send(&mut hub, link, 1)), spent(), "велели спрашивать");

    set(&mut hub, sound(130));
    send(&mut hub, link, 30).unwrap();
    assert_eq!(code(send(&mut hub, link, 1)), spent(), "прибавили тридцать");
}

/// Вариант из выдачи убрали или добавили: отданное там, где действуют обе, засчитано, а чужое место — нет.
#[test]
fn the_count_follows_the_place() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let capped = |bytes, variants: &[u64]| {
        let mut grants = sound(bytes);
        grants[0].scope.variants = variants.iter().copied().map(VariantId).collect();
        grants
    };
    let link = join_guest(&mut hub, "listener", capped(100, &[1, 2]), at(0));
    let set = |hub: &mut Hub, grants| {
        hub.set_rights(owner, &connector("listener"), rights(grants), at(1))
            .unwrap();
    };
    let send = |hub: &mut Hub, variant, bytes| {
        let need = Need::new(Right::ReadSound)
            .in_variant(VariantId(variant))
            .sending(bytes);
        hub.authorize(link, &need, at(1)).map(drop)
    };
    send(&mut hub, 1, 100).unwrap();
    set(&mut hub, capped(100, &[1]));
    assert_eq!(code(send(&mut hub, 1, 1)), spent(), "место сузили");
    set(&mut hub, capped(100, &[1, 2, 3]));
    assert_eq!(code(send(&mut hub, 3, 1)), spent(), "место расширили");

    // У двух выдач в списке счёт у каждой свой, и другой вариант начинает с нуля.
    set(&mut hub, [capped(100, &[1, 2]), capped(100, &[4])].concat());
    send(&mut hub, 4, 100).unwrap();
    assert_eq!(code(send(&mut hub, 4, 1)), spent());
    assert_eq!(code(send(&mut hub, 1, 1)), spent());
    set(&mut hub, capped(100, &[5]));
    send(&mut hub, 5, 100).unwrap();
}

/// Владельца спросили — и отданное всё равно идёт в счёт предела. Ответ открывает не больше, чем было в вопросе.
#[test]
fn bytes_are_counted_under_a_question_too() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let asks = vec![at_most(100, Right::ReadSound, Decision::Ask)];
    let link = join_guest(&mut hub, "listener", asks, at(0));
    let question = |refusal: Refusal| {
        assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
        QuestionId(refusal.details["question"].as_u64().unwrap())
    };
    let first = question(send(&mut hub, link, 40).unwrap_err());
    let hour = Answer::For(Duration::from_secs(3600));
    hub.answer(owner, first, hour, at(1)).unwrap();
    send(&mut hub, link, 40).unwrap();
    let larger = question(send(&mut hub, link, 41).unwrap_err());
    assert_ne!(larger, first, "разрешали сорок, а не сорок один");
    send(&mut hub, link, 40).unwrap();
    assert_eq!(code(send(&mut hub, link, 40)), spent(), "два раза по сорок");
    send(&mut hub, link, 20).unwrap();
    assert_eq!(code(send(&mut hub, link, 1)), spent());
}

/// «Сто байт сразу, ещё сто — спросив»: у двух строк на одно и то же место счёт у каждой свой.
#[test]
fn free_bytes_and_asked_bytes_are_counted_apart() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = vec![
        at_most(100, Right::ReadSound, Decision::Allow),
        at_most(100, Right::ReadSound, Decision::Ask),
    ];
    let link = join_guest(&mut hub, "listener", grants, at(0));
    send(&mut hub, link, 100).unwrap();
    let refusal = send(&mut hub, link, 100).unwrap_err();
    let question = QuestionId(refusal.details["question"].as_u64().unwrap());
    hub.answer(owner, question, Answer::Once, at(1)).unwrap();
    send(&mut hub, link, 100).unwrap();
    assert_eq!(code(send(&mut hub, link, 1)), spent());
}

/// Предел байт у запрета смысла не имеет, и запрет из-за него не заканчивается.
#[test]
fn a_ban_does_not_run_out() {
    let mut hub = hub();
    let mut ban = at_most(10, Right::ReadSound, Decision::Deny);
    ban.scope.variants = vec![VariantId(1)];
    let grants = vec![ban, allow(Right::ReadSound)];
    let link = join_guest(&mut hub, "listener", grants, at(0));
    let need = |variant| {
        Need::new(Right::ReadSound)
            .in_variant(VariantId(variant))
            .sending(1000)
    };
    let denied = (RefusalCode::Forbidden, reasons::DENIED.to_owned());
    assert_eq!(code(hub.authorize(link, &need(1), at(0))), denied);
    assert!(hub.authorize(link, &need(2), at(0)).is_ok());
}

/// Папки сравниваются настоящими путями: вложенная — то же место, соседняя — другое.
#[cfg(unix)]
#[test]
fn the_count_follows_the_folder() {
    use std::{fs, path::Path};

    struct Disk(std::path::PathBuf);
    impl Drop for Disk {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    let name = format!("kernel-bytes-{}", std::process::id());
    let disk = Disk(std::env::temp_dir().join(name));
    for folder in ["films/day", "music"] {
        fs::create_dir_all(disk.0.join(folder)).unwrap();
    }
    let path = |inside: &str| disk.0.join(inside);
    let in_folder = |inside: &str| {
        let mut capped = at_most(100, Right::ReadFiles, Decision::Allow);
        capped.scope.folders = vec![path(inside).display().to_string()];
        vec![capped]
    };
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "reader", in_folder("films"), at(0));
    let read = |hub: &mut Hub, file: &Path, bytes| {
        let real = RealPath::find(&DiskFiles, file).unwrap();
        let need = Need::new(Right::ReadFiles).at(real).sending(bytes);
        hub.authorize(link, &need, at(1)).map(drop)
    };
    read(&mut hub, &path("films/day/one.mp4"), 100).unwrap();
    for folder in ["films/day", "films"] {
        hub.set_rights(
            owner,
            &connector("reader"),
            rights(in_folder(folder)),
            at(1),
        )
        .unwrap();
        let again = read(&mut hub, &path("films/day/one.mp4"), 1);
        assert_eq!(code(again), spent(), "{folder}");
    }
    let music = rights(in_folder("music"));
    hub.set_rights(owner, &connector("reader"), music, at(1))
        .unwrap();
    read(&mut hub, &path("music/song.flac"), 100).unwrap();
}
