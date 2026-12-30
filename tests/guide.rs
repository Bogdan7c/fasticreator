//! Разговоры из `docs/core/clients.md` повторяются против настоящей службы слово в слово: описание не расходится с делом.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod service;

use client::protocol::Value;
use service::*;
use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::Shutdown,
    os::unix::net::UnixStream,
};

const GUIDE: &str = include_str!("../docs/core/clients.md");

/// Коннектор и секрет, которыми представляются в описании.
const CONNECTOR: &str = "my-helper-1a2b3c";
const SECRET: &str = "fcreator_this-one-is-only-an-example";

/// «Здесь будет ваше».
const ANYTHING: &str = "…";

struct Line {
    is_ours: bool,
    message: Value,
}

/// Разговоры описания, помеченные этими словами: каждый идёт по своей связи.
fn dialogs(mark: &str) -> Vec<Vec<Line>> {
    let start = format!("```json {mark}\n");
    let blocks = GUIDE.split(start.as_str()).skip(1);
    let read = |block: &str| {
        let lines = block.split("\n```").next().unwrap().lines();
        lines
            .map(|line| {
                let (side, message) = line.split_once(' ').unwrap();
                Line {
                    is_ours: match side {
                        "→" => true,
                        "←" => false,
                        _ => panic!("чья это строка: {line}"),
                    },
                    message: serde_json::from_str(message).unwrap(),
                }
            })
            .collect()
    };
    blocks.map(read).collect()
}

/// В ответе может быть больше, чем названо, но не меньше и не другое.
fn check(written: &Value, heard: &Value, line: &str) {
    match (written, heard) {
        (Value::String(any), _) if any == ANYTHING => {}
        (Value::Object(written), Value::Object(heard)) => {
            for (name, value) in written {
                let heard = heard.get(name);
                check(value, heard.unwrap_or(&Value::Null), line);
            }
        }
        (Value::Array(written), Value::Array(heard)) if written.len() == heard.len() => {
            for (written, heard) in written.iter().zip(heard) {
                check(written, heard, line);
            }
        }
        _ => assert_eq!(written, heard, "в описании: {line}"),
    }
}

/// Подставляет вместо «…» то, что ядро назвало раньше.
fn fill(message: &mut Value, session: &Value) {
    if let Some(place) = message.pointer_mut("/resume/session")
        && place == ANYTHING
    {
        *place = session.clone();
    }
}

#[test]
fn every_conversation_of_the_guide_is_true() {
    let machine = Machine::new("guide");
    let helper = machine.connector(&["--level", "edit"]);
    let dialogs = dialogs("dialog");
    assert!(dialogs.len() >= 5, "разговоров мало: {}", dialogs.len());
    repeat(dialogs, &machine.serve(None), &helper);
}

/// Кадр в описании нарисован по-настоящему: проект с белым прямоугольником, видеокарта — какая есть.
#[test]
fn the_conversation_about_a_frame_is_true() {
    let machine = Machine::new("guide-frame");
    let helper = machine.connector(&["--level", "edit"]);
    let dialogs = dialogs("dialog with a card");
    assert_eq!(dialogs.len(), 1);
    let service = machine.serve_on_a_card(Some(&machine.film_with_a_tone()));
    repeat(dialogs, &service, &helper);
}

/// Настройки открывает только своё право: ни одна ступень его не даёт.
#[test]
fn the_conversation_about_the_settings_is_true() {
    let machine = Machine::new("guide-settings");
    let helper = machine.connector(&["--level", "watch", "--change-settings"]);
    let dialogs = dialogs("dialog with the settings");
    assert_eq!(dialogs.len(), 1);
    repeat(dialogs, &machine.serve(None), &helper);
}

/// И полки человека: менять их ступень `edit` тоже не даёт.
#[test]
fn the_conversation_about_the_shelves_is_true() {
    let machine = Machine::new("guide-shelves");
    let helper = machine.connector(&["--level", "watch", "--change-shelves"]);
    let dialogs = dialogs("dialog with the shelves");
    assert_eq!(dialogs.len(), 1);
    repeat(dialogs, &machine.serve(None), &helper);
}

/// Говорит со службой слово в слово и сверяет ответы.
fn repeat(dialogs: Vec<Vec<Line>>, service: &Service, (connector, secret): &(String, String)) {
    let mut session = Value::Null;
    for dialog in dialogs {
        let mut socket = UnixStream::connect(&service.address).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut heard = BufReader::new(socket.try_clone().unwrap());
        for mut line in dialog {
            let written = line.message.to_string();
            if line.is_ours {
                fill(&mut line.message, &session);
                let sent = line.message.to_string();
                let sent = sent.replace(CONNECTOR, connector).replace(SECRET, secret);
                writeln!(socket, "{sent}").unwrap();
                continue;
            }
            let mut answer = String::new();
            heard.read_line(&mut answer).unwrap();
            let answer: Value = serde_json::from_str(&answer).unwrap();
            check(
                &line.message,
                &answer,
                &format!("{written}\nна деле: {answer}"),
            );
            if answer["type"] == "welcome" {
                session = answer["session"].clone();
            }
        }
        // Следующий разговор начинают, когда прежний закончился: в описании они идут один за другим.
        socket.shutdown(Shutdown::Write).unwrap();
        let mut rest = String::new();
        heard.read_to_string(&mut rest).unwrap();
    }
}
