//! Помощник, который остался без редактора: того убили снаружи, и убить самого помощника уже некому.
#![cfg(target_os = "linux")]

mod own_home;

use serde_json::json;
use std::{
    io::{PipeReader, PipeWriter, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Дольше этого помощник не живёт: терпения у него на десять секунд, остальное — на занятую машину.
const PATIENCE: Duration = Duration::from_secs(40);

/// Канал, в который больше ничего не влезет: кто пишет в него, стоит, пока его не прочтут.
fn full_pipe() -> (PipeReader, PipeWriter) {
    let (reader, writer) = std::io::pipe().unwrap();
    let mut filling = writer.try_clone().unwrap();
    let (told, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while filling
            .write(&[b'.'; 1024])
            .is_ok_and(|_| told.send(()).is_ok())
        {}
    });
    // Перестал отзываться — встал: места больше нет.
    while heard.recv_timeout(Duration::from_secs(1)).is_ok() {}
    (reader, writer)
}

/// Он читает файл, из которого никто ничего не напишет, и просьбы остановиться не слышит. Закрылся его вход — он уходит сам. Жаловаться ему некому: канал ошибок
/// забит, и слово перед выходом держало бы его вечно.
#[test]
fn a_stuck_helper_does_not_outlive_the_editor() {
    for is_heard in [true, false] {
        let name = format!("fasticreator-lonely-{is_heard}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let dead = folder.join("dead.mp4");
        let made = Command::new("mkfifo").arg(&dead).status().unwrap();
        assert!(made.success());
        let (_reader, errors) = if is_heard {
            std::io::pipe().unwrap()
        } else {
            full_pipe()
        };
        leaves_by_itself(&dead, errors);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

fn leaves_by_itself(dead: &Path, errors: PipeWriter) {
    let mut helper = own_home::editor()
        .arg("--cache-helper")
        // Помощнику окно не нужно, и сеанс рабочего стола он не ищет.
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(errors)
        .spawn()
        .unwrap();
    let mut input = helper.stdin.take().unwrap();
    let task = json!({ "kind": "weigh_file", "source": dead, "from": 0 });
    writeln!(input, "{task}").unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let is_stuck = helper.try_wait().unwrap().is_none();
    assert!(is_stuck, "проверять некого: он ушёл и так");
    drop(input);
    let deadline = Instant::now() + PATIENCE;
    while helper.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            helper.kill().unwrap();
            helper.wait().unwrap();
            panic!("помощник пережил редактора");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
