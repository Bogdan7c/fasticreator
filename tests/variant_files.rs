//! Рабочие ветки и файл проекта между настоящими процессами: правка в ветке не пропадает ни по сигналу, ни когда файла у проекта нет, ни
//! когда файл изменил кто-то другой. Всюду смотрят на то, что после процессов осталось на диске.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client,
    protocol::{MakeVariant, Place, VariantId},
};
use document::project_file::load_document;
use serde_json::json;
use service::*;
use std::path::Path;

/// Машина, где в файл пишут только по просьбе и в самом конце, и программа с правом сохранять куда угодно в её папке.
fn machine(name: &str) -> (Machine, (String, String)) {
    let machine = Machine::new(name);
    machine.write_settings("autosave = false\n");
    let folder = machine.0.path().to_str().unwrap().to_owned();
    let helper = machine.connector(&["--level", "edit", "--folder", &folder]);
    (machine, helper)
}

/// Заводит ветку от главной.
fn branch(client: &Client, name: &str) -> VariantId {
    let wanted = MakeVariant {
        name: name.to_owned(),
        parent: VariantId::MAIN,
        at: None,
    };
    client.make_variant(&wanted).unwrap().id
}

fn mark_in(client: &Client, variant: VariantId, at: &str) {
    let list = client.variants().unwrap();
    let revision = list.iter().find(|own| own.id == variant).unwrap().revision;
    let edit = client.edit(Place::root(variant), revision);
    let edit = edit.command("marker.add", json!({ "at": at }));
    edit.send().unwrap();
}

/// Метки главной и каждой ветки.
fn marks_in(path: &Path) -> (usize, Vec<(String, usize)>) {
    let loaded = load_document(path).unwrap();
    let list = loaded.variants.list.into_iter();
    let list = list.map(|own| (own.name, own.document.markers().len()));
    (loaded.document.markers().len(), list.collect())
}

fn named(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    let list = list
        .iter()
        .map(|(name, marks)| ((*name).to_owned(), *marks));
    list.collect()
}

/// Главная сохранена, а последняя правка вышла в ветке. По сигналу она ложится в тот же файл, и рядом не остаётся ничего.
#[test]
fn a_signal_writes_the_work_of_every_branch() {
    let (machine, helper) = machine("variants-signal");
    let film = machine.film();
    let before = markers_in(&film);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    let bright = branch(&client, "Bright");
    mark(&client, "1s").unwrap();
    client.act("project.save", json!({})).unwrap();
    mark_in(&client, bright, "2s");
    mark_in(&client, bright, "3s");
    drop(client);
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");
    let wanted = named(&[("Bright", before + 2)]);
    assert_eq!(marks_in(&film), (before + 1, wanted));
    assert!(copies_of(&machine).is_empty());
}

/// Файла у проекта нет, а вся работа — в ветке. Копия хранит обе; следующий запуск открывает её с веткой и даёт сохранить под именем, и
/// тогда копия исчезает.
#[test]
fn unnamed_work_in_a_branch_comes_back_from_the_copy() {
    let (machine, helper) = machine("variants-unnamed");
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    let bright = branch(&client, "Bright");
    mark_in(&client, bright, "1s");
    drop(client);
    assert!(service.stop().status.success());
    let copy = copies_of(&machine).remove(0);
    assert_eq!(marks_in(&copy), (0, named(&[("Bright", 1)])));

    let service = machine.serve(Some(&copy));
    let client = service.connect(&helper).unwrap();
    mark_in(&client, bright, "2s");
    let film = machine.0.file("film.fcreator");
    client
        .act("project.save_as", json!({ "path": film }))
        .unwrap();
    assert_eq!(marks_in(&film), (0, named(&[("Bright", 2)])));
    assert!(!copy.exists(), "всё, что в ней было, лежит в своём файле");
    drop(client);
    assert!(service.stop().status.success());
}

/// Два процесса открыли один проект, и оба правят ветки. Файл достаётся первому; второму в него нельзя, и вся его работа, с веткой
/// вместе, лежит копией. Ни одна ветка не пропала.
#[test]
fn a_foreign_version_of_the_file_and_our_branches_both_survive() {
    let (one, ann) = machine("variants-first");
    let (two, bob) = machine("variants-second");
    let film = one.film();
    let before = markers_in(&film);
    let first = one.serve(Some(&film));
    let ann = first.connect(&ann).unwrap();
    let second = two.serve(Some(&film));
    let bob = second.connect(&bob).unwrap();
    let theirs = branch(&ann, "Theirs");
    mark_in(&ann, theirs, "1s");
    let ours = branch(&bob, "Ours");
    mark_in(&bob, ours, "1s");
    mark_in(&bob, ours, "2s");
    drop(ann);
    assert!(first.stop().status.success());
    let theirs = (before, named(&[("Theirs", before + 1)]));
    assert_eq!(marks_in(&film), theirs);
    drop(bob);
    let output = second.stop();
    assert!(!output.status.success(), "о таком служба говорит кодом");
    assert_eq!(marks_in(&film), theirs, "чужая версия цела");
    let copies = copies_of(&two);
    assert_eq!(copies.len(), 1);
    let ours = (before, named(&[("Ours", before + 2)]));
    assert_eq!(marks_in(&copies[0]), ours);
}

/// Первый процесс ушёл, файла не тронув: пишет второй, и правка, сделанная им в ветке, пока файл был чужим, ложится туда же.
#[test]
fn the_second_process_saves_its_branch_when_the_first_leaves() {
    let (one, _) = machine("variants-owner");
    let (two, bob) = machine("variants-heir");
    let film = one.film();
    let before = markers_in(&film);
    let first = one.serve(Some(&film));
    let second = two.serve(Some(&film));
    let bob = second.connect(&bob).unwrap();
    let bright = branch(&bob, "Bright");
    mark_in(&bob, bright, "1s");
    let refused = bob.act("project.save", json!({})).unwrap_err();
    assert_eq!(refused.reason(), Some("file.open_elsewhere"));
    assert!(first.stop().status.success());
    drop(bob);
    assert!(second.stop().status.success());
    let wanted = named(&[("Bright", before + 1)]);
    assert_eq!(marks_in(&film), (before, wanted));
}
