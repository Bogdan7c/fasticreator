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

/// Что считают с начала: номера событий, версии документа и версии всей работы. Каждый запуск службы начинает счёты со своих случайных чисел,
/// поэтому в разговорах они написаны так, будто начаты с нуля.
#[derive(Clone, Copy)]
enum Count {
    Events,
    Revisions,
    Work,
}

/// Под каким именем ответа лежит номер какого счёта.
fn counted_by(name: &str) -> Option<Count> {
    match name {
        "revision" => Some(Count::Revisions),
        "work" => Some(Count::Work),
        name if EVENT_NUMBERS.contains(&name) => Some(Count::Events),
        _ => None,
    }
}

/// Под этими именами в сообщениях лежат номера событий.
const EVENT_NUMBERS: [&str; 6] = ["after", "event", "number", "resume_after", "seen", "up_to"];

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
fn check(written: &Value, heard: &Value, line: &str, learned: &mut Learned) {
    match (written, heard) {
        (Value::String(any), _) if any == ANYTHING => {}
        (Value::Object(written), Value::Object(heard)) => {
            for (name, value) in written {
                let heard = heard.get(name).unwrap_or(&Value::Null);
                let numbers = value.as_u64().zip(heard.as_u64());
                match numbers.zip(counted_by(name)) {
                    Some(((written, heard), count)) => {
                        learned.compare(count, written, heard, line);
                    }
                    None => check(value, heard, line, learned),
                }
            }
        }
        (Value::Array(written), Value::Array(heard)) if written.len() == heard.len() => {
            for (written, heard) in written.iter().zip(heard) {
                check(written, heard, line, learned);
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
    /// Номер взятой аренды: в разговоре на его месте стоит «…».
    lease: Value,
    /// С каких чисел служба начала счёты: узнают по первым номерам, названным в описании. По порядку [`Count`].
    counted_from: [Option<u64>; 3],
}

impl Learned {
    fn note(&mut self, answer: &Value) {
        if answer["type"] == "welcome" {
            self.session = answer["session"].clone();
            self.event = answer["event"].clone();
        }
        if let Some(lease) = answer.pointer("/lease/id") {
            self.lease = lease.clone();
        }
        for event in ["/page/event", "/situation/event", "/number"] {
            if let Some(event) = answer.pointer(event) {
                self.event = event.clone();
            }
        }
    }

    /// Номера сверяют не сами по себе, а от начала счёта: сдвиг у всех разговоров службы один.
    fn compare(&mut self, count: Count, written: u64, heard: u64, line: &str) {
        let counted_from =
            *self.counted_from[count as usize].get_or_insert_with(|| heard.saturating_sub(written));
        assert_eq!(counted_from + written, heard, "в описании: {line}");
    }

    fn shift(&self, number: Option<&mut Value>, count: Count) {
        if let Some(number) = number
            && let (Some(written), Some(counted_from)) =
                (number.as_u64(), self.counted_from[count as usize])
        {
            *number = Value::from(counted_from + written);
        }
    }

    /// Подставляет вместо «…» то, что ядро назвало, а написанные номера сдвигает к счётам службы. `expected` внутри входа
    /// действия — версия настроек или полки, её не трогают; `at` там же числом — версия ветки.
    fn fill(&self, message: &mut Value) {
        let sent = [
            ("after", Count::Events),
            ("seen", Count::Events),
            ("expected", Count::Revisions),
        ];
        for (name, count) in sent {
            let number = message.get_mut(name);
            self.shift(number, count);
        }
        self.shift(message.pointer_mut("/input/at"), Count::Revisions);
        self.shift(message.pointer_mut("/input/work"), Count::Work);
        let named = [
            ("/resume/session", &self.session),
            ("/seen", &self.event),
            ("/resource", &self.lease),
        ];
        for (place, value) in named {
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
            let shown = format!("{written}\nна деле: {answer}");
            check(&line.message, &answer, &shown, &mut learned);
            learned.note(&answer);
        }
        // Следующий разговор начинают, когда прежний закончился: в описании они идут один за другим.
        socket.shutdown(Shutdown::Write).unwrap();
        let mut rest = String::new();
        heard.read_to_string(&mut rest).unwrap();
    }
}
