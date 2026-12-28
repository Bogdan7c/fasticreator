//! Локальный канал: чья папка, чей сокет и разговор строками, как его повёл бы сценарий оболочки.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::{LocalPlace, OpenError};
use common::*;
use protocol::*;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    time::Duration,
};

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
            name: "editor.sock".to_owned(),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn mode(path: &std::path::Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_socket_and_its_folder_are_for_the_owner_only() {
    let bench = Bench::new();
    let folder = Folder::new("private");
    let local = bench.door.open_local(&folder.place()).unwrap();
    assert_eq!(mode(&folder.0), 0o700);
    assert_eq!(mode(local.path()), 0o600);
    let path = local.path().to_owned();
    drop(local);
    assert!(!path.exists(), "за собой убрали");
}

/// Папку, куда могут зайти другие, дверь не исправляет молча, а называет.
#[test]
fn a_folder_open_to_others_is_refused() {
    let bench = Bench::new();
    let folder = Folder::new("open");
    fs::create_dir(&folder.0).unwrap();
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = bench.door.open_local(&folder.place()).err().unwrap();
    assert!(matches!(refused, OpenError::NotPrivate(named) if named == folder.0));
    assert_eq!(mode(&folder.0), 0o755);
    // Ссылка на закрытую папку — тоже не она.
    let link = Folder::new("link");
    fs::set_permissions(&folder.0, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&folder.0, &link.0).unwrap();
    let refused = bench.door.open_local(&link.place()).err().unwrap();
    assert!(matches!(refused, OpenError::NotPrivate(_)));
    fs::remove_file(&link.0).unwrap();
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
    let hello = json!({ "type": "hello", "version": VERSION, "name": "Shell" });
    writeln!(asks, "{hello}").unwrap();
    let mut answers = BufReader::new(answers);
    let mut welcome = String::new();
    answers.read_line(&mut welcome).unwrap();
    assert!(welcome.contains("welcome"), "{welcome}");
    bench.door.end_all();
    assert!(bench.door.wait_until_empty(Duration::from_secs(10)));
    talk.join().unwrap().unwrap();
    drop(asks);
}

/// Имя сокета у системы короткое. Длинному пути отказывают словами о длине, а не загадочным «invalid argument», и папок ради
/// него не заводят. Самый длинный из возможных при этом работает.
#[test]
fn a_path_too_long_for_a_socket_is_named_so() {
    let bench = Bench::new();
    let folder = Folder::new("long");
    let place = |bytes: usize| {
        let name = "editor.sock";
        let around = folder.0.as_os_str().len() + name.len() + 2;
        LocalPlace {
            folder: folder.0.join("n".repeat(bytes - around)),
            name: name.to_owned(),
        }
    };
    let longest = if cfg!(target_os = "linux") { 107 } else { 103 };
    let refused = bench.door.open_local(&place(longest + 1)).err().unwrap();
    assert!(
        matches!(refused, OpenError::TooLong { bytes, most, .. } if (bytes, most) == (longest + 1, longest)),
        "{refused}"
    );
    assert!(refused.to_string().contains("choose a shorter folder"));
    assert!(!folder.0.exists());
    let local = bench.door.open_local(&place(longest)).unwrap();
    UnixStream::connect(local.path()).unwrap();
}

/// Упавшая программа оставила сокет: его заменяют. Живой чужой и обычный файл — нет.
#[test]
fn a_dead_socket_is_replaced_and_a_live_one_is_not() {
    let bench = Bench::new();
    let folder = Folder::new("leftover");
    let place = folder.place();
    drop(bench.door.open_local(&place).unwrap());
    let path = folder.0.join(&place.name);
    drop(UnixListener::bind(&path).unwrap());
    assert!(path.exists(), "сокет остался");
    let first = bench.door.open_local(&place).unwrap();
    let taken = bench.door.open_local(&place).err().unwrap();
    assert!(matches!(taken, OpenError::Taken));
    UnixStream::connect(first.path()).unwrap();
    drop(first);
    fs::write(&path, "notes").unwrap();
    let file = bench.door.open_local(&place).err().unwrap();
    assert!(matches!(file, OpenError::Taken));
    assert_eq!(fs::read_to_string(&path).unwrap(), "notes");
}

/// Так говорит сценарий оболочки: прислал всё разом, закрыл свою половину и читает ответы до конца.
#[test]
fn a_script_that_sends_everything_and_hangs_up_gets_every_answer() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let before = bench.markers();
    let revision = bench.host.revision().0;
    let mut socket = UnixStream::connect(local.path()).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut lines = vec![
        json!({ "type": "knock", "connector": "script", "secret": secret.reveal() }),
        json!({ "type": "hello", "version": VERSION, "name": "Shell" }),
    ];
    // Больше, чем дверь берёт вперёд.
    for id in 1..=20 {
        lines.push(json!({
            "type": "request", "id": id, "do": "edit", "operation": format!("line-{id}"),
            "place": { "variant": 1 }, "expected": revision,
            "commands": [{ "op": "marker.add", "input": { "at": format!("{id}s") } }],
        }));
    }
    for line in lines {
        writeln!(socket, "{line}").unwrap();
    }
    socket.shutdown(Shutdown::Write).unwrap();
    let answers = BufReader::new(socket).lines();
    let answers: Vec<Value> = answers
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(answers[0]["type"], "welcome");
    let ids: Vec<_> = answers[1..].iter().map(|one| one["id"].as_u64()).collect();
    assert_eq!(ids, (1..=20).map(Some).collect::<Vec<_>>());
    assert!(answers[1..].iter().all(|one| one["type"] == "receipt"));
    assert_eq!(bench.markers(), before + 20);
}

/// Строка длиннее предела: ответ приходит раньше, чем она кончилась, и разговор на этом закончен. У чужака предел меньше.
#[test]
fn an_endless_line_is_cut_before_it_ends() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let knock = json!({ "type": "knock", "connector": "script", "secret": secret.reveal() });
    let hello = json!({ "type": "hello", "version": VERSION, "name": "Shell" });
    let most = door_limits().largest_message_bytes;
    for (greeting, sent) in [
        (String::new(), 100_000),
        (format!("{knock}\n{hello}\n"), most + 1),
    ] {
        let mut socket = UnixStream::connect(local.path()).unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        socket.write_all(greeting.as_bytes()).unwrap();
        // Перевода строки не будет никогда.
        let _ = socket.write_all("x".repeat(sent).as_bytes());
        let mut answers = BufReader::new(socket).lines();
        if !greeting.is_empty() {
            assert!(answers.next().unwrap().unwrap().contains("welcome"));
        }
        let last: Value = serde_json::from_str(&answers.next().unwrap().unwrap()).unwrap();
        assert_eq!(last["refusal"]["reason"], "message.too_large");
        // Дальше только конец: недочитанное чужое может вернуться и обрывом.
        assert!(!matches!(answers.next(), Some(Ok(_))));
    }
}

/// Локальный канал закрыли — его гости отключены, а соседний канал цел.
#[test]
fn closing_one_door_leaves_the_other_open() {
    let mut bench = Bench::new();
    let secret = bench.connector("script", allow(&TO_EDIT));
    let local = bench.open_local();
    let web = bench.open_web();
    let path = local.path().to_owned();
    let mut socket = UnixStream::connect(&path).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    let knock = json!({ "type": "knock", "connector": "script", "secret": secret.reveal() });
    let hello = json!({ "type": "hello", "version": VERSION, "name": "Shell" });
    write!(socket, "{knock}\n{hello}\n").unwrap();
    let mut answers = BufReader::new(socket).lines();
    assert!(answers.next().unwrap().unwrap().contains("welcome"));
    drop(local);
    assert!(answers.next().is_none_or(|line| line.is_err()));
    assert!(UnixStream::connect(&path).is_err());
    std::net::TcpStream::connect(web.address()).unwrap();
}
