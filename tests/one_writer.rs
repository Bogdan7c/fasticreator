//! У файла проекта один пишущий, и это видно между настоящими процессами: две службы на одном файле, убитый хозяин, чужая запись,
//! ссылки и папка только для чтения. Окно в тех же случаях проверяет `src/app/ending_tests.rs`: дорога у них общая.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::Client;
use serde_json::json;
use service::*;
use std::{
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::Path,
};

const ELSEWHERE: &str = "file.open_elsewhere";
const CHANGED: &str = "file.changed_outside";

/// Машина, где в файл пишут только по просьбе и в самом конце: иначе исход решало бы, успело ли автосохранение.
fn machine(name: &str) -> (Machine, (String, String)) {
    let machine = Machine::on_disk(name);
    machine.write_settings("autosave = false\n");
    let helper = machine.connector(&["--level", "edit"]);
    (machine, helper)
}

fn save(client: &Client) -> Result<(), String> {
    let saved = client.act("project.save", json!({}));
    saved
        .map(drop)
        .map_err(|error| error.reason().unwrap().to_owned())
}

/// Два процесса открыли один проект. Пишет тот, кто пришёл первым; второй правит и узнаёт, почему его работа не в файле. Первый
/// ушёл, файл прежний — пишет второй.
#[test]
fn the_second_process_writes_only_after_the_first_leaves() {
    let (one, ann) = machine("writer-one");
    let (two, bob) = machine("writer-two");
    let film = one.film();
    let before = markers_in(&film);
    let first = one.serve(Some(&film));
    let ann = first.connect(&ann).unwrap();
    save(&ann).unwrap();
    let second = two.serve(Some(&film));
    let bob = second.connect(&bob).unwrap();
    let trouble = bob.situation().unwrap().file_trouble;
    assert_eq!(trouble.as_deref(), Some(ELSEWHERE));
    mark(&bob, "1s").unwrap();
    mark(&bob, "2s").unwrap();
    assert_eq!(save(&bob), Err(ELSEWHERE.to_owned()));
    assert_eq!(markers_in(&film), before);
    drop(ann);
    assert!(first.stop().status.success());
    save(&bob).unwrap();
    assert_eq!(markers_in(&film), before + 2);
    assert_eq!(bob.situation().unwrap().file_trouble, None);
    drop(bob);
    assert!(second.stop().status.success());
    let beside = fs::read_dir(film.parent().unwrap()).unwrap();
    let names = beside.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let locks: Vec<_> = names.filter(|name| name.ends_with(".lock")).collect();
    assert!(
        locks.is_empty(),
        "после ухода ничего не осталось: {locks:?}"
    );
}

/// Хозяина файла убили. Файл замка остался, но никого не держит, и работу соседа никто не теряет.
#[test]
fn a_killed_owner_frees_the_file_at_once() {
    let (one, _) = machine("writer-killed");
    let (two, bob) = machine("writer-heir");
    let film = one.film();
    let before = markers_in(&film);
    let first = one.serve(Some(&film));
    let second = two.serve(Some(&film));
    let bob = second.connect(&bob).unwrap();
    mark(&bob, "1s").unwrap();
    assert_eq!(save(&bob), Err(ELSEWHERE.to_owned()));
    first.kill();
    assert!(film.with_file_name(".film.fcreator.lock").exists());
    save(&bob).unwrap();
    assert_eq!(markers_in(&film), before + 1);
    drop(bob);
    assert!(second.stop().status.success());
    assert!(!film.with_file_name(".film.fcreator.lock").exists());
}

/// Первый сохранил своё и ушёл. Второй открыл файл раньше, и записать поверх ему не дают ни по просьбе, ни в самом конце: его
/// работа лежит копией.
#[test]
fn the_work_of_the_first_survives_the_second() {
    let (one, ann) = machine("writer-first");
    let (two, bob) = machine("writer-late");
    let film = one.film();
    let before = markers_in(&film);
    let first = one.serve(Some(&film));
    let second = two.serve(Some(&film));
    let bob = second.connect(&bob).unwrap();
    for at in ["1s", "2s", "3s"] {
        mark(&bob, at).unwrap();
    }
    mark(&first.connect(&ann).unwrap(), "5s").unwrap();
    assert!(first.stop().status.success());
    assert_eq!(markers_in(&film), before + 1);
    assert_eq!(save(&bob), Err(CHANGED.to_owned()));
    let output = second.stop();
    assert!(!output.status.success(), "о таком служба говорит кодом");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("changed by another program"), "{said}");
    assert_eq!(markers_in(&film), before + 1);
    let copies = copies_of(&two);
    assert_eq!(copies.len(), 1);
    assert_eq!(markers_in(&copies[0]), before + 3);
}

/// Файл изменил тот, кто о замках не знает, да ещё так, что размер и время прежние. Согласие заменить его — явное.
#[test]
fn a_foreign_write_of_the_same_size_and_time_survives() {
    let (machine, helper) = machine("writer-same-size");
    let film = machine.film();
    let before = markers_in(&film);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    mark(&client, "1s").unwrap();
    let known = fs::metadata(&film).unwrap();
    let mut foreign = fs::read(&film).unwrap();
    let digit = foreign.iter().rposition(u8::is_ascii_digit).unwrap();
    foreign[digit] = if foreign[digit] == b'1' { b'2' } else { b'1' };
    fs::write(&film, &foreign).unwrap();
    let file = fs::File::options().write(true).open(&film).unwrap();
    file.set_modified(known.modified().unwrap()).unwrap();
    let now = fs::metadata(&film).unwrap();
    assert_eq!(
        (now.len(), now.mtime_nsec()),
        (known.len(), known.mtime_nsec())
    );
    assert_eq!(save(&client), Err(CHANGED.to_owned()));
    assert_eq!(fs::read(&film).unwrap(), foreign);
    let over = json!({ "path": film, "if_exists": "replace" });
    let refused = client.act("project.save_as", over).unwrap_err();
    assert_eq!(
        refused.reason(),
        Some("right.not_granted"),
        "и для этого нужно право писать файлы"
    );
    drop(client);
    assert!(!service.stop().status.success());
    assert_eq!(fs::read(&film).unwrap(), foreign);
    assert_eq!(markers_in(&copies_of(&machine)[0]), before + 1);
}

/// Проект открыли по символьной ссылке: пишут в сам файл, и сосед, открывший его по настоящему имени, видит, что он занят.
#[test]
fn a_symbolic_link_is_the_same_project() {
    let (one, ann) = machine("writer-link");
    let (two, _) = machine("writer-real-name");
    let film = one.film();
    let before = markers_in(&film);
    let link = two.0.file("shortcut.fcreator");
    std::os::unix::fs::symlink(&film, &link).unwrap();
    let first = one.serve(Some(&link));
    let ann = first.connect(&ann).unwrap();
    mark(&ann, "1s").unwrap();
    save(&ann).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(markers_in(&film), before + 1);
    let second = two.serve(Some(&film));
    let output = second.stop();
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("already open in another window"), "{said}");
}

/// Жёсткая ссылка — второе имя того же содержимого. Первая запись их разводит, и дальше у каждого имени своя работа.
#[test]
fn both_names_of_a_hard_link_keep_their_own_work() {
    let (one, ann) = machine("writer-hard-one");
    let (two, bob) = machine("writer-hard-two");
    let film = one.film();
    let before = markers_in(&film);
    let twin = two.0.file("twin.fcreator");
    fs::hard_link(&film, &twin).unwrap();
    let (first, second) = (one.serve(Some(&film)), two.serve(Some(&twin)));
    let (ann, bob) = (first.connect(&ann).unwrap(), second.connect(&bob).unwrap());
    mark(&ann, "1s").unwrap();
    save(&ann).unwrap();
    for at in ["1s", "2s"] {
        mark(&bob, at).unwrap();
    }
    save(&bob).unwrap();
    mark(&ann, "3s").unwrap();
    mark(&ann, "4s").unwrap();
    save(&ann).unwrap();
    assert_eq!(markers_in(&film), before + 3);
    assert_eq!(markers_in(&twin), before + 2);
}

/// Папка только для чтения. Замка в ней не поставить, но открыть и править проект это не мешает; отказ в записи честный, а работа
/// в конце лежит в стороне.
#[test]
fn a_read_only_folder_opens_and_loses_nothing() {
    let (machine, helper) = machine("writer-read-only");
    let folder = machine.0.file("locked");
    fs::create_dir(&folder).unwrap();
    let film = folder.join("film.fcreator");
    fs::rename(machine.film(), &film).unwrap();
    let before = markers_in(&film);
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    assert_eq!(client.situation().unwrap().file_trouble, None);
    mark(&client, "1s").unwrap();
    assert_eq!(save(&client), Err("file.not_written".to_owned()));
    let trouble = client.situation().unwrap().file_trouble;
    assert_eq!(trouble.as_deref(), Some("file.not_written"));
    drop(client);
    let output = service.stop();
    allow(0o700);
    assert!(!output.status.success());
    assert_eq!(markers_in(&film), before);
    let entries = fs::read_dir(&folder).unwrap().count();
    assert_eq!(entries, 1, "в папку ничего не добавилось");
    let copies = copies_of(&machine);
    assert_eq!(markers_in(&copies[0]), before + 1);
    assert_eq!(
        copies[0].file_name(),
        Path::new("film.fcreator").file_name()
    );
}
