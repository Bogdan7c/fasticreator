//! Именованный канал Windows: как его находят, кому не верят и что бывает только с ним. Сам канал проверяет крейт `pipes`.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::{LocalPlace, OpenError};
use common::*;
use protocol::*;
use serde_json::json;
use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Write as _},
    path::PathBuf,
    sync::mpsc,
};

/// Открывает канал так, как открыла бы его программа на любом языке: имя из файла, а дальше обычный файл.
fn open_like_a_file(local: &channel::LocalDoor) -> File {
    let name = fs::read_to_string(local.path()).unwrap();
    let mut options = File::options();
    options.read(true).write(true).open(name.trim()).unwrap()
}

#[test]
fn a_program_without_our_library_reads_the_name_and_talks() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let (before, revision) = (bench.markers(), bench.host.revision().0);
    let mut file = open_like_a_file(&local);
    // У обычного файла сроков нет, поэтому за временем смотрят отсюда.
    let (told, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = [
            json!({ "type": "knock", "connector": "script", "secret": secret.reveal() }),
            json!({ "type": "hello", "version": VERSION, "name": "Script" }),
            json!({
                "type": "request", "id": 1, "do": "edit", "operation": "by-file",
                "place": { "variant": 1 }, "expected": revision,
                "commands": [{ "op": "marker.add", "input": { "at": "1s" } }],
            }),
        ];
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
        for line in BufReader::new(file).lines().take(2) {
            let answer: Value = serde_json::from_str(&line.unwrap()).unwrap();
            told.send(answer).unwrap();
        }
    });
    assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["type"], "welcome");
    assert_eq!(heard.recv_timeout(PATIENCE).unwrap()["type"], "receipt");
    assert_eq!(bench.markers(), before + 1);
}

/// Снаружи личной папки канал не заводят: кому ещё туда есть ход, без небезопасных вызовов не узнать. Совет назван в отказе.
#[test]
fn a_folder_outside_the_personal_one_is_refused() {
    let bench = Bench::new();
    let folder = PathBuf::from(std::env::var_os("PUBLIC").unwrap())
        .join(format!("fcw-outside-{}", std::process::id()));
    let place = LocalPlace {
        folder: folder.clone(),
        name: "editor.pipe".to_owned(),
    };
    let refused = bench.door.open_local(&place).err().unwrap();
    assert!(refused.to_string().contains("%LOCALAPPDATA%"), "{refused}");
    assert!(matches!(refused, OpenError::NotPrivate(named) if named == folder));
    assert!(!folder.exists(), "ничего не завели");
}

/// Имя каждый раз новое: подсмотренное вчера сегодня ни к чему.
#[test]
fn every_opening_has_its_own_name() {
    let bench = Bench::new();
    let name = || {
        let local = bench.open_local();
        fs::read_to_string(local.path()).unwrap()
    };
    assert_ne!(name(), name());
}
