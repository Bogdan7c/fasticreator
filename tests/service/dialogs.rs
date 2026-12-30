//! Разговоры из `docs/core/clients.md` и тот, кто повторяет их слово в слово. Пользуются им и проверки службы, и проверки живого
//! окна: описание одно, и расходиться с делом ему негде.
#![cfg(unix)]
use serde_json::Value;
use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};

const GUIDE: &str = include_str!("../../docs/core/clients.md");

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Коннектор и секрет, которыми представляются в описании.
const CONNECTOR: &str = "my-helper-1a2b3c";
const SECRET: &str = "fcreator_this-one-is-only-an-example";

/// «Здесь будет ваше».
const ANYTHING: &str = "…";

pub struct Line {
    is_ours: bool,
    message: Value,
}

/// Разговоры описания, помеченные этими словами: каждый идёт по своей связи.
pub fn dialogs(mark: &str) -> Vec<Vec<Line>> {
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

/// То, что ядро назвало раньше и чем программа отвечает ему дальше.
#[derive(Default)]
struct Learned {
    session: Value,
    /// Последнее событие, о котором рассказали.
    event: Value,
}

impl Learned {
    fn note(&mut self, answer: &Value) {
        if answer["type"] == "welcome" {
            self.session = answer["session"].clone();
        }
        for event in ["/page/event", "/situation/event", "/number"] {
            if let Some(event) = answer.pointer(event) {
                self.event = event.clone();
            }
        }
    }

    /// Подставляет вместо «…» то, что ядро назвало.
    fn fill(&self, message: &mut Value) {
        for (place, value) in [("/resume/session", &self.session), ("/seen", &self.event)] {
            if let Some(place) = message.pointer_mut(place)
                && place == ANYTHING
            {
                *place = value.clone();
            }
        }
    }
}

/// Говорит слово в слово и сверяет ответы.
pub fn repeat(dialogs: Vec<Vec<Line>>, address: &Path, (connector, secret): (&str, &str)) {
    let mut learned = Learned::default();
    for dialog in dialogs {
        let mut socket = UnixStream::connect(address).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut heard = BufReader::new(socket.try_clone().unwrap());
        for mut line in dialog {
            let written = line.message.to_string();
            if line.is_ours {
                learned.fill(&mut line.message);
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
            learned.note(&answer);
        }
        // Следующий разговор начинают, когда прежний закончился: в описании они идут один за другим.
        socket.shutdown(Shutdown::Write).unwrap();
        let mut rest = String::new();
        heard.read_to_string(&mut rest).unwrap();
    }
}
