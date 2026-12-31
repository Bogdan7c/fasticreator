//! Помощник, который остался без редактора: того убили снаружи, и убить самого помощника уже некому.
#![cfg(target_os = "linux")]

mod own_home;

use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Дольше этого помощник не живёт: терпения у него на десять секунд, остальное — на занятую машину.
const PATIENCE: Duration = Duration::from_secs(60);

/// Он читает файл, из которого никто ничего не напишет, и просьбы остановиться не слышит. Закрылся его вход — он уходит сам.
#[test]
fn a_stuck_helper_does_not_outlive_the_editor() {
    let folder = std::env::temp_dir().join(format!("fasticreator-lonely-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let dead = folder.join("dead.mp4");
    let made = Command::new("mkfifo").arg(&dead).status().unwrap();
    assert!(made.success());
    let mut helper = own_home::editor()
        .arg("--cache-helper")
        // Помощнику окно не нужно, и сеанс рабочего стола он не ищет.
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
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
    std::fs::remove_dir_all(folder).unwrap();
}
