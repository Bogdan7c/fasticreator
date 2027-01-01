//! Программа, собранная только из библиотеки `client` (пример `tour`), против службы без окна: два настоящих процесса и один
//! канал между ними. Проходит весь круг: открыть проект, узнать действия, прочитать, поправить, услышать, получить кадр и
//! вывести отрезок.
//!
//! Вывод видео требует кодера видеокарты, поэтому он отдельной проверкой и запускается один:
//! `cargo test -p fasticreator --test serve_sdk -- --ignored`.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::protocol::{Place, VariantId};
use serde_json::json;
use service::*;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// Пример собирают вместе с проверками (`cargo xtask check` строит все примеры), и лежит он рядом с ними.
fn tour() -> Command {
    let own = std::env::current_exe().unwrap();
    let built = own.parent().and_then(|deps| deps.parent()).unwrap();
    let path: PathBuf = built.join("examples").join("tour");
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/client/examples/tour.rs");
    if let Err(why) = engine::test_program::is_fresh(&path, &own) {
        panic!("пересоберите пример: cargo build -p client --examples ({why})");
    }
    Command::new(path)
}

fn run_tour(
    service: &Service,
    (connector, secret): &(String, String),
    project: &Path,
    export: Option<&Path>,
) -> Output {
    let mut command = tour();
    command.arg(connector).arg(project);
    if let Some(folder) = export {
        command.arg("--export").arg(folder);
    }
    command.arg(&service.address);
    command.env("FASTICREATOR_SECRET", secret);
    command.output().unwrap()
}

/// Число после метки в строке, которая с неё начинается.
fn middle_of_frame(said: &str, when: &str) -> u8 {
    let start = format!("frame {when}: 320x180");
    let line = said.lines().find(|line| line.starts_with(&start));
    let line = line.unwrap_or_else(|| panic!("нет кадра «{when}»:\n{said}"));
    let red = line
        .split("middle ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next());
    red.unwrap().parse().unwrap()
}

/// Открыть, узнать, прочитать, поправить, услышать и увидеть на кадре — всё чужой программой; а что правка ушла в общую
/// сессию и в файл, проверяют уже своими глазами.
#[test]
fn an_outside_program_opens_reads_edits_and_sees_the_frame() {
    let machine = Machine::new("serve-sdk");
    let film = machine.film_with_a_tone();
    let allowed = machine.0.path().to_str().unwrap().to_owned();
    let helper = machine.connector(&["--level", "edit", "--folder", &allowed]);
    // Служба начинает с пустого проекта: открыть фильм — дело самой программы.
    let service = machine.serve_on_a_card(None);
    let output = run_tour(&service, &helper, &film, None);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    for words in [
        "opened: version",
        "clip.set_look: ready",
        "project.frame: ready",
        "opacity 100",
        "edited: version",
        "heard: “Dim the shape”",
        "opacity now: 50",
        "export: not asked",
    ] {
        assert!(said.contains(words), "нет «{words}» в:\n{said}");
    }
    // Фигура посередине кадра: притушенная, она темнее прежней, но всё ещё видна.
    let (before, after) = (
        middle_of_frame(&said, "before"),
        middle_of_frame(&said, "after"),
    );
    assert!(before > 250, "{before}");
    assert!(after < before - 20 && after > 5, "{after}");

    // Правка общая: её видит другое подключение, а после конца службы она в файле.
    let own = service.connect(&helper).unwrap();
    assert_eq!(shape_opacity(&own), 50.0);
    drop(own);
    assert!(service.stop().status.success());
    let again = machine.serve(Some(&film));
    assert_eq!(shape_opacity(&again.connect(&helper).unwrap()), 50.0);
}

fn shape_opacity(client: &client::Client) -> f64 {
    let place = Place::root(VariantId(1));
    let filter = json!({ "kind": "shape" });
    let mut pages = client.pages("clip.list", filter, place.clone());
    let shape = pages.next().unwrap().unwrap().items[0]["clip"].clone();
    let mut pages = client.pages("object.get", json!({ "object": shape }), place);
    let found = pages.next().unwrap().unwrap().items;
    found["look"]["opacity"].as_f64().unwrap()
}

/// Программа открыла проект и тут же действует. Открыла его она сама, поэтому «открыт другой проект» ей не отвечают, даже
/// когда рассказ о смене проекта ещё не дошёл.
#[test]
fn an_action_right_after_opening_is_not_refused() {
    let machine = Machine::new("serve-sdk-open");
    let film = machine.film();
    let other = machine.0.file("other.fcreator");
    std::fs::copy(&film, &other).unwrap();
    let allowed = machine.0.path().to_str().unwrap().to_owned();
    let helper = machine.connector(&["--level", "edit", "--folder", &allowed]);
    let service = machine.serve(None);
    let client = service.connect(&helper).unwrap();
    for turn in 0..40 {
        let next = if turn % 2 == 0 { &film } else { &other };
        let work = client.situation().unwrap().work;
        let input = json!({ "path": next, "unsaved": "discard", "work": work });
        client.act("project.open", input).unwrap();
        let saved = client.act("project.save", json!({}));
        saved.unwrap_or_else(|error| panic!("после открытия номер {turn}: {error}"));
    }
    drop(client);
    assert!(service.stop().status.success());
}

/// Без права на папку чужая программа проект не откроет и ничего в нём не поменяет: решает редактор, а не она.
#[test]
fn an_outside_program_is_refused_a_project_outside_its_folders() {
    let machine = Machine::new("serve-sdk-outside");
    let film = machine.film_with_a_tone();
    let modest = machine.connector(&["--level", "edit"]);
    let service = machine.serve_on_a_card(None);
    let output = run_tour(&service, &modest, &film, None);
    assert!(!output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("Refused"), "{said}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "");
}

/// Отрезок в файл от начала до конца: заказала чужая программа, писал отдельный процесс, прочитал посторонний `ffprobe`. Отрезок
/// в секунду из двух, а папка названа по-русски и со значком.
#[test]
#[ignore = "нужен кодер видеокарты; запускать отдельно от остальных"]
fn an_outside_program_exports_a_range() {
    let machine = Machine::new("serve-sdk-export");
    let film = machine.film_with_a_tone();
    let allowed = machine.0.path().to_str().unwrap().to_owned();
    let folder = machine.0.file("Видео для монтажа 🎬");
    std::fs::create_dir(&folder).unwrap();
    let trusted = machine.connector(&["--level", "edit", "--folder", &allowed, "--export"]);
    let service = machine.serve_on_a_card(None);
    let output = run_tour(&service, &trusted, &film, Some(&folder));
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8(output.stdout).unwrap();
    for words in ["export: ordered", "export: done", "file: "] {
        assert!(said.contains(words), "нет «{words}» в:\n{said}");
    }
    let probe = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(folder.join("tour.mp4"))
        .output()
        .unwrap();
    let length: f64 = String::from_utf8(probe.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!((length - 1.0).abs() < 0.1, "{length}");
    assert!(service.stop().status.success());
}
