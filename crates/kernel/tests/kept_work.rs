//! Работа, которую берегут от пропажи: по счёту работы судят, что новее, а спасённая копия открывается со всеми ветками.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow, code,
    desk::{Client, Desk, MAIN, clips, fade, film, opened, settings},
};
use document::{
    editor::{DocumentOrigin, SaveState, SaveTarget},
    model::project::Project,
    project_file::{SavedVariant, Variants},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::time::SystemTime;

fn desk() -> (Desk, Client, String) {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clip = clips(&desk.document()).remove(0);
    (desk, ann, clip)
}

fn save(desk: &Desk) {
    let begin = desk.host.begin_save(SaveTarget::OwnFile, Cause::kernel());
    let ticket = begin.unwrap().ticket;
    assert!(desk.host.complete_save(ticket, SystemTime::UNIX_EPOCH));
}

/// По этому счёту решают, есть ли в копии то, чего нет в файле. Поэтому он растёт с каждой переменой, которая ложится в файл, в какой бы
/// ветке она ни вышла, и не идёт назад, даже когда закрывают ветку с самой свежей правкой.
#[test]
fn every_change_of_what_is_saved_moves_the_work_on() {
    let (desk, ann, clip) = desk();
    let mut before = desk.host.work_version();
    let mut moved = |what: &str| {
        let now = desk.host.work_version();
        assert!(now > before, "{what}: {before:?} -> {now:?}");
        before = now;
    };
    let made = ann.branch("bright");
    moved("завели ветку");
    ann.send_in(made, "fade", vec![fade(&clip, 40.0)]).unwrap();
    moved("поправили ветку");
    let name = json!({ "variant": made, "name": "Dark", "at": ann.revision_of(made) });
    ann.act("rename", "variant.rename", name).unwrap();
    moved("переименовали");
    ann.undo_in(made, "undo").unwrap();
    moved("отменили в ветке");
    ann.send("main", vec![fade(&clip, 50.0)]).unwrap();
    moved("поправили главную");
    ann.redo_in(made, "redo").unwrap();
    moved("вернули в ветке");
    ann.drop_branch("drop", made).unwrap();
    moved("закрыли ветку с самой свежей правкой");
    ann.send("again", vec![fade(&clip, 60.0)]).unwrap();
    moved("поправили главную после этого");
    desk.host.open(opened(film())).unwrap();
    moved("открыли другой проект");
}

/// Начатая запись знает, что в неё вошло: правка, вышедшая следом в другой ветке, новее её, а сама запись счёта не двигает.
#[test]
fn a_save_knows_what_it_holds() {
    let (desk, ann, clip) = desk();
    let made = ann.branch("bright");
    let begin = desk.host.begin_save(SaveTarget::OwnFile, Cause::kernel());
    let begin = begin.unwrap();
    assert_eq!(begin.at.work, desk.host.work_version());
    ann.send_in(made, "fade", vec![fade(&clip, 40.0)]).unwrap();
    let (kept, now) = desk.host.work();
    assert!(now.work > begin.at.work);
    let of_branch = |list: &[SavedVariant]| list[0].document.clone();
    assert_ne!(
        of_branch(&kept.variants.list),
        of_branch(&begin.variants.list)
    );
    let ended = desk
        .host
        .complete_save(begin.ticket, SystemTime::UNIX_EPOCH);
    assert!(ended);
    assert_eq!(desk.host.work().1, now);
}

/// Выбор ветки — не работа: согласия расстаться с ней он не отменяет, спрашивать о нём нечего. Но миг это уже другой: копия, снятая
/// после, открылась бы не там, где файл.
#[test]
fn a_chosen_branch_is_another_moment_but_not_new_work() {
    let (desk, ann, _) = desk();
    let window = desk.owner();
    let made = ann.branch("bright");
    let before = desk.host.work().1;
    window.choose("look", made).unwrap();
    let after = desk.host.work().1;
    assert_eq!(after.work, before.work);
    assert!(after.covers(before) && !before.covers(after));
    window.choose("the same", made).unwrap();
    ann.choose("her own", MAIN).unwrap();
    assert_eq!(desk.host.work().1, after, "показанная ветка прежняя");
    // Ветку убрали, и показывают снова ту, из которой она выросла.
    window.drop_branch("drop", made).unwrap();
    let closed = desk.host.work().1;
    assert!(closed.choices > after.choices && closed.covers(after));
}

/// Человека спросили о потере, а чужая программа тем временем закрыла ветку, в которой была самая свежая правка, и завела другую работу.
/// Согласие было не об этом.
#[test]
fn consent_to_lose_does_not_outlive_a_closed_branch() {
    let (desk, ann, clip) = desk();
    save(&desk);
    ann.send("main", vec![fade(&clip, 50.0)]).unwrap();
    let agreed = desk.host.parting_with_all();
    let made = ann.branch("bright");
    ann.send_in(made, "fade", vec![fade(&clip, 40.0)]).unwrap();
    ann.drop_branch("drop", made).unwrap();
    let open = |parting| desk.host.open_losing(opened(film()), parting);
    let refused = code(open(agreed));
    assert_eq!(refused.1, reasons::PROJECT_UNSAVED);
    open(desk.host.parting_with_all()).unwrap();
}

/// Копия, которую спасли, с веткой: `main` и `branch` — что лежит в главной и в ветке. Показывали ветку.
fn rescued(main: Project, branch: Project) -> Opened {
    let list = vec![SavedVariant {
        id: 2,
        name: "Bright".to_owned(),
        parent: 1,
        made_by: None,
        base: film(),
        document: branch,
    }];
    Opened {
        document: main,
        origin: DocumentOrigin::Rescued,
        untied: Vec::new(),
        variants: Variants {
            shown: 2,
            next: 3,
            list,
        },
    }
}

/// Своего файла у спасённой работы нет, и не сохранено в ней всё: и главная, и каждая ветка. Показывают ту же ветку. Записали — сохранено
/// тоже всё.
#[test]
fn a_rescued_project_has_no_branch_in_a_file() {
    let desk = Desk::opening(rescued(film(), film()), settings(), |ports| ports);
    let window = desk.owner();
    let unsaved = || {
        let list = window.list().into_iter();
        list.map(|own| own.is_unsaved).collect::<Vec<_>>()
    };
    assert_eq!(window.situation().variant, VariantId(2));
    assert_eq!(unsaved(), [Some(true), Some(true)]);
    assert_eq!(window.situation().file, FileState::Unsaved);
    save(&desk);
    assert_eq!(unsaved(), [Some(false), Some(false)]);
    assert_eq!(window.situation().file, FileState::Saved);
}

/// Вся спасённая работа — в ветке, а главная пуста. Терять всё равно есть что.
#[test]
fn work_only_in_a_branch_of_a_copy_is_work() {
    let nothing = Project::new(film().settings());
    let desk = Desk::opening(rescued(nothing, film()), settings(), |ports| ports);
    let window = desk.owner();
    assert_eq!(window.situation().file, FileState::Unsaved);
    let seen = desk.session.view(desk.window).unwrap();
    assert_eq!(seen.file, SaveState::Dirty);
    let refused = desk.host.open_losing(
        opened(film()),
        Parting::losing_nothing(desk.host.project_turn()),
    );
    assert_eq!(code(refused).1, reasons::PROJECT_UNSAVED);
}

/// Файл у веток один. О том, что в него не записать, узнаёт и помощник, которому открыта одна его ветка.
#[test]
fn a_helper_of_one_branch_hears_of_the_trouble_with_the_file() {
    let (desk, ann, _) = desk();
    let made = ann.branch("bright");
    let only_there = Grant {
        scope: Scope {
            variants: vec![made],
            ..Scope::default()
        },
        ..allow(Right::ReadProject)
    };
    let helper = desk.join("helper", vec![only_there]);
    helper.listen(&[Topic::Document]);
    desk.host
        .tell_file_trouble(Some(reasons::FILE_CHANGED_OUTSIDE));
    let told = helper.news().into_iter().find_map(|body| match body {
        EventBody::FileTrouble { reason, variant } => Some((reason, variant)),
        _ => None,
    });
    let reason = Some(reasons::FILE_CHANGED_OUTSIDE.to_owned());
    assert_eq!(told, Some((reason, MAIN)));
}
