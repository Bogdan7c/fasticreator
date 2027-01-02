//! Рабочие ветки и файл проекта между настоящими процессами: правка в ветке не пропадает ни по сигналу, ни когда файла у проекта нет, ни
//! когда файл изменил кто-то другой. Всюду смотрят на то, что после процессов осталось на диске.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::{
    Client,
    protocol::{MakeVariant, Place, VariantId},
};
use document::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MediaPlace, NewTrackPlace, Project, Speed},
        time::{Time, TimeRange},
    },
    project_file::{AtomicProjectWriter, load_document, save_document},
    test_support::DirectEdits as _,
};
use serde_json::json;
use service::*;
use std::path::{Path, PathBuf};

/// Машина, где в файл пишут только по просьбе и в самом конце, и программа с правом сохранять куда угодно в её папке.
fn machine(name: &str) -> (Machine, (String, String)) {
    let machine = Machine::on_disk(name);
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

/// Сколько весит «видео» из этой проверки. Настоящее не нужно: веткам незачем его даже читать.
const VIDEO_BYTES: usize = 32 << 20;

/// Проект с одним большим файлом, клип которого стоит на дорожке.
fn film_with_a_video(machine: &Machine) -> (PathBuf, PathBuf) {
    let video = machine.0.file("video.mp4");
    let bytes: Vec<u8> = (0..VIDEO_BYTES).map(|at| (at % 251) as u8).collect();
    std::fs::write(&video, bytes).unwrap();
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(2.0).unwrap()).unwrap();
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Audio);
    let source =
        MediaSourceSpec::new("video.mp4", streams, range.end()).with_path(video.to_str().unwrap());
    let source = project.add_source(source).unwrap();
    let clip = ClipSpec::media("video.mp4", source, range, Time::ZERO, Speed::NORMAL)
        .with_stream(MediaKind::Audio);
    let below = MediaPlace::NewTrack(NewTrackPlace::Bottom);
    project.insert_media(clip, below).unwrap();
    let path = machine.0.file("film.fcreator");
    save_document(&project, &path, &AtomicProjectWriter::new()).unwrap();
    (path, video)
}

/// Все файлы под домом проверки и их размеры, кроме самого видео.
fn sizes(machine: &Machine, video: &Path) -> Vec<(PathBuf, usize)> {
    let kept = machine.everything_kept().into_iter();
    let kept = kept.filter(|(path, _)| path != video);
    kept.map(|(path, bytes)| (path, bytes.len())).collect()
}

/// Три ветки и правки в них ничего не копируют из видео: файл не меняется и не появляется вторым, на диске прибавляются только
/// строки проекта, а каждая ветка называет тот же самый файл.
#[test]
fn variants_do_not_copy_the_video() {
    let (machine, helper) = machine("variants-video");
    let (film, video) = film_with_a_video(&machine);
    let written = std::fs::metadata(&video).unwrap().modified().unwrap();
    let service = machine.serve(Some(&film));
    let client = service.connect(&helper).unwrap();
    let before: usize = sizes(&machine, &video).iter().map(|(_, size)| size).sum();
    for name in ["one", "two", "three"] {
        let variant = branch(&client, name);
        mark_in(&client, variant, "1s");
    }
    client.act("project.save", json!({})).unwrap();
    drop(client);
    let output = service.stop();
    assert!(output.status.success(), "{output:?}");

    let after = sizes(&machine, &video);
    let grown = after.iter().map(|(_, size)| size).sum::<usize>() - before;
    assert!(
        grown < 256 << 10,
        "на диске прибавилось {grown} байт: {after:?}"
    );
    assert!(
        after.iter().all(|(_, size)| *size < 1 << 20),
        "копия видео: {after:?}"
    );
    assert_eq!(
        std::fs::metadata(&video).unwrap().modified().unwrap(),
        written
    );
    let loaded = load_document(&film).unwrap();
    let branches = loaded.variants.list.iter().map(|own| &own.document);
    for document in branches.chain([&loaded.document]) {
        let [source] = document.media_sources() else {
            panic!("источник один: {:?}", document.media_sources());
        };
        assert_eq!(source.asset_path().map(Path::new), Some(video.as_path()));
    }
    assert_eq!(loaded.variants.list.len(), 3);
}
