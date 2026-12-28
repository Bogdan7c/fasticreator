//! Локальный канал: один и тот же разговор на всех системах, как его повёл бы сценарий оболочки. То, что бывает только на одной
//! из них, — в `local_unix.rs` и `local_windows.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::{DoorLimits, LocalPlace, OpenError, Way, Why};
use common::{
    caller::{Caller, leave_dead},
    *,
};
use protocol::*;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

/// Закрытая дверь отпускает намного раньше. Столько же и дольше ждали бы здесь того, кто не ответит никогда.
const SOON: Duration = Duration::from_secs(10);

/// Своя папка проверки; кончится вместе с ней.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fcl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self(folder)
    }

    fn place(&self) -> LocalPlace {
        LocalPlace {
            folder: self.0.clone(),
            name: format!("editor.{}", LocalPlace::EXTENSION),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn knock(name: &str, secret: &str) -> Value {
    json!({ "type": "knock", "connector": name, "secret": secret })
}

fn hello() -> Value {
    json!({ "type": "hello", "version": VERSION, "name": "Shell" })
}

fn read(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
}

fn reason(message: &Value) -> &str {
    message["refusal"]["reason"].as_str().unwrap_or("")
}

/// Представляется правильно и слышит приветствие.
fn come_in(local: &channel::LocalDoor, name: &str) -> BufReader<Caller> {
    let mut caller = BufReader::new(Caller::come(local));
    let knock = knock(name, secret_of(name).reveal());
    write!(caller.get_mut(), "{knock}\n{}\n", hello()).unwrap();
    let mut welcome = String::new();
    caller.read_line(&mut welcome).unwrap();
    assert_eq!(read(&welcome)["type"], "welcome", "{welcome}");
    caller
}

/// Файл, по которому канал находят, появляется вместе с ним и вместе с ним уходит.
#[test]
fn a_closed_channel_leaves_nothing_behind() {
    let bench = Bench::new();
    let folder = Folder::new("nothing");
    let local = bench.door.open_local(&folder.place()).unwrap();
    let path = local.path().to_owned();
    assert_eq!(path, folder.0.join(folder.place().name));
    assert!(path.exists());
    drop(local);
    assert!(!path.exists(), "за собой убрали");
    assert!(Caller::at(&path).is_err());
}

/// Упавший редактор оставил файл: его заменяют. Живой чужой и обычный файл — нет.
#[test]
fn a_dead_channel_is_replaced_and_a_live_one_is_not() {
    let bench = Bench::new();
    let folder = Folder::new("leftover");
    let place = folder.place();
    drop(bench.door.open_local(&place).unwrap());
    let path = folder.0.join(&place.name);
    leave_dead(&path);
    assert!(Caller::at(&path).is_err());
    let first = bench.door.open_local(&place).unwrap();
    let taken = bench.door.open_local(&place).err().unwrap();
    assert!(matches!(taken, OpenError::Taken));
    Caller::come(&first);
    drop(first);
    fs::write(&path, "notes").unwrap();
    let file = bench.door.open_local(&place).err().unwrap();
    assert!(matches!(file, OpenError::Taken));
    assert_eq!(fs::read_to_string(&path).unwrap(), "notes");
}

/// Так говорит сценарий оболочки: прислал всё разом и читает ответы. Где у канала есть половины, свою он закрывает и читает до
/// конца, а где их нет, считает ответы сам.
#[test]
fn a_script_that_sends_everything_at_once_gets_every_answer() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let before = bench.markers();
    let revision = bench.host.revision().0;
    let mut caller = Caller::come(&local);
    let mut lines = vec![knock("script", secret.reveal()), hello()];
    // Больше, чем дверь берёт вперёд.
    for id in 1..=20 {
        lines.push(json!({
            "type": "request", "id": id, "do": "edit", "operation": format!("line-{id}"),
            "place": { "variant": 1 }, "expected": revision,
            "commands": [{ "op": "marker.add", "input": { "at": format!("{id}s") } }],
        }));
    }
    for line in lines {
        writeln!(caller, "{line}").unwrap();
    }
    #[cfg(unix)]
    caller.finish_speaking();
    let mut answers = BufReader::new(caller).lines();
    let heard = answers.by_ref().take(21);
    let heard: Vec<Value> = heard.map(|line| read(&line.unwrap())).collect();
    #[cfg(unix)]
    assert!(answers.next().is_none(), "дальше только конец");
    assert_eq!(heard[0]["type"], "welcome");
    let ids: Vec<_> = heard[1..].iter().map(|one| one["id"].as_u64()).collect();
    assert_eq!(ids, (1..=20).map(Some).collect::<Vec<_>>());
    assert!(heard[1..].iter().all(|one| one["type"] == "receipt"));
    assert_eq!(bench.markers(), before + 20);
}

/// Отказ доходит целиком, а за ним сразу конец: ждать дверь никого не заставляет.
#[test]
fn a_wrong_secret_ends_the_talk() {
    let mut bench = Bench::new();
    bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let mut caller = Caller::come(&local);
    let guess = knock("script", "guessed-secret-guessed-secret-guessed");
    writeln!(caller, "{guess}").unwrap();
    let mut answers = BufReader::new(caller).lines();
    let refused = read(&answers.next().unwrap().unwrap());
    assert_eq!(reason(&refused), "connection.not_admitted");
    assert!(answers.next().is_none(), "связь закончена");
    let turned = &bench.door.turned_away()[0];
    assert_eq!((turned.why, turned.way), (Why::NotAdmitted, Way::Local));
}

/// Строка длиннее предела: ответ приходит раньше, чем она кончилась, и разговор на этом закончен. У чужака предел меньше.
#[test]
fn an_endless_line_is_cut_before_it_ends() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let most = door_limits().largest_message_bytes;
    for (greeting, sent) in [
        (String::new(), 100_000),
        (
            format!("{}\n{}\n", knock("script", secret.reveal()), hello()),
            most + 1,
        ),
    ] {
        let mut caller = Caller::come(&local);
        caller.write_all(greeting.as_bytes()).unwrap();
        // Перевода строки не будет никогда.
        let _ = caller.write_all("x".repeat(sent).as_bytes());
        let mut answers = BufReader::new(caller).lines();
        if !greeting.is_empty() {
            assert!(answers.next().unwrap().unwrap().contains("welcome"));
        }
        let last = read(&answers.next().unwrap().unwrap());
        assert_eq!(reason(&last), "message.too_large");
        // Дальше только конец: недочитанное чужое может вернуться и обрывом.
        assert!(!matches!(answers.next(), Some(Ok(_))));
    }
}

/// Кто пришёл и молчит, тому срок на приветствие вышел, и ему об этом говорят.
#[test]
fn a_silent_stranger_is_told_that_the_time_is_up() {
    let bench = Bench::with(Setting {
        door: DoorLimits {
            greet_within: Duration::from_millis(200),
            ..door_limits()
        },
        ..Setting::default()
    });
    let local = bench.open_local();
    for begun in ["", r#"{"type":"kno"#] {
        let mut caller = Caller::come(&local);
        write!(caller, "{begun}").unwrap();
        let mut answers = BufReader::new(caller).lines();
        let refused = read(&answers.next().unwrap().unwrap());
        assert_eq!(reason(&refused), "connection.greeting_late", "{begun:?}");
        assert!(answers.next().is_none());
    }
    assert_eq!(bench.door.turned_away()[0].why, Why::Late);
}

/// Чужаки приходят один за другим: половина бросает на полуслове, половина молчит. Дверь держит их не больше, чем велено,
/// лишним отвечает, а свой клиент после них входит.
#[test]
fn a_crowd_of_strangers_does_not_lock_the_door() {
    let limits = DoorLimits {
        greet_within: Duration::from_millis(500),
        ..door_limits()
    };
    let mut bench = Bench::with(Setting {
        door: limits,
        ..Setting::default()
    });
    bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let mut silent = Vec::new();
    for number in 0..300 {
        let mut stranger = Caller::come(&local);
        if number % 2 == 0 {
            // Дверь могла уже отказать: тогда писать некуда.
            let _ = stranger.write_all(b"{\"type\":\"kn");
        } else {
            silent.push(stranger);
        }
        assert!(bench.door.connections().len() <= limits.strangers);
    }
    let answers: Vec<Value> = silent
        .into_iter()
        .filter_map(|stranger| BufReader::new(stranger).lines().next())
        .map(|line| read(&line.unwrap()))
        .collect();
    assert_eq!(answers.len(), 150, "каждому сказали почему");
    let crowded = answers
        .iter()
        .filter(|one| reason(one) == "connection.crowded");
    assert!(crowded.count() > 50);
    wait("чужаки ушли", || {
        bench.door.connections().is_empty()
    });
    come_in(&local, "script");
}

/// Клиент просит и не читает. Через срок с ним рвут связь, а соседу он не мешает.
#[test]
fn a_client_that_does_not_read_is_cut() {
    let mut bench = Bench::with(Setting {
        door: DoorLimits {
            stalled_after: Duration::from_millis(300),
            ..door_limits()
        },
        ..Setting::default()
    });
    bench.connector("deaf", allow(&TO_EDIT));
    bench.connector("other", allow(&TO_EDIT));
    let local = bench.open_local();
    let mut deaf = come_in(&local, "deaf");
    let mut other = come_in(&local, "other");
    ask_without_reading(deaf.get_mut());
    let is_here = |name: &str| {
        let connections = bench.door.connections();
        let mut named = connections.iter().filter_map(|one| one.connector.as_ref());
        named.any(|connector| connector.as_str() == name)
    };
    wait("молчуна отключили", || !is_here("deaf"));
    let asked = json!({ "type": "request", "id": 1, "do": "situation" });
    writeln!(other.get_mut(), "{asked}").unwrap();
    let mut answer = String::new();
    other.read_line(&mut answer).unwrap();
    assert_eq!(read(&answer)["type"], "situation");
}

/// Ответы на это занимают мегабайты, а читать их никто не будет: место у канала кончится.
fn ask_without_reading(caller: &mut Caller) {
    caller.wait_at_most(PATIENCE, Duration::from_millis(50));
    for id in 1..200 {
        let asked = json!({ "type": "request", "id": id, "do": "capabilities" });
        if caller.write_all(format!("{asked}\n").as_bytes()).is_err() {
            break;
        }
    }
}

/// За дверью молчит чужак, молчит свой и не читает глухой. Закрывают её сразу: ждать, пока они уйдут сами, пришлось бы вечно.
#[test]
fn a_closing_door_waits_for_nobody() {
    let mut bench = Bench::new();
    bench.connector("silent", allow(&TO_EDIT));
    bench.connector("deaf", allow(&TO_EDIT));
    let local = bench.open_local();
    let mut deaf = come_in(&local, "deaf");
    ask_without_reading(deaf.get_mut());
    let mut stranger = BufReader::new(Caller::come(&local));
    let mut silent = come_in(&local, "silent");
    let begun = Instant::now();
    drop(local);
    wait("все отключены", || {
        bench.door.connections().is_empty()
    });
    assert!(begun.elapsed() < SOON, "{:?}", begun.elapsed());
    for caller in [&mut stranger, &mut silent] {
        let mut last = String::new();
        let end = caller.read_line(&mut last);
        assert!(end.is_err() || last.is_empty(), "{last}");
    }
}

/// Локальный канал закрыли — его гости отключены, а соседний канал цел.
#[test]
fn closing_one_door_leaves_the_other_open() {
    let mut bench = Bench::new();
    bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let web = bench.open_web();
    let path = local.path().to_owned();
    let mut answers = come_in(&local, "script").lines();
    drop(local);
    assert!(answers.next().is_none_or(|line| line.is_err()));
    assert!(Caller::at(&path).is_err());
    std::net::TcpStream::connect(web.address()).unwrap();
}

/// Поток, который дала сама программа, прервать нечем: его читатель спит, пока не закроют другой конец. Разговор по нему всё
/// равно кончается, как только связь оборвали, даже если сказать друг другу нечего.
#[test]
fn a_cut_talk_through_streams_does_not_wait_for_the_stream_to_close() {
    let bench = Bench::new();
    let (from, mut asks) = std::io::pipe().unwrap();
    let (answers, to) = std::io::pipe().unwrap();
    let door = bench.door.clone();
    let connector = ConnectorId::new("launcher").unwrap();
    let talk = std::thread::spawn(move || door.converse(from, to, connector));
    writeln!(asks, "{}", hello()).unwrap();
    let mut answers = BufReader::new(answers);
    let mut welcome = String::new();
    answers.read_line(&mut welcome).unwrap();
    assert!(welcome.contains("welcome"), "{welcome}");
    bench.door.end_all();
    assert!(bench.door.wait_until_empty(Duration::from_secs(10)));
    talk.join().unwrap().unwrap();
    drop(asks);
}
