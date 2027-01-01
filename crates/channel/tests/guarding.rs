//! Дверь против чужих и неловких: неверный секрет, чужая страница, огромное и битое сообщение, толпа и клиент, который не
//! читает. Говорят с ней руками, без библиотеки: библиотека таких ошибок не делает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::{DoorLimits, Origin, Pass, SecretPrint, Way, Why};
use common::*;
use protocol::*;
use serde_json::json;
use std::{
    io::{ErrorKind, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};
use tungstenite::{
    Error, Message, WebSocket,
    client::IntoClientRequest,
    http::{HeaderValue, StatusCode},
};

type Socket = WebSocket<TcpStream>;

/// Стучится в веб-канал с этими заголовками.
fn shake(at: SocketAddr, path: &str, headers: &[(&'static str, &str)]) -> Result<Socket, Error> {
    let mut request = format!("ws://{at}{path}").into_client_request().unwrap();
    for (name, value) in headers {
        let value = HeaderValue::from_str(value).unwrap();
        if *name == "Host" {
            request.headers_mut().insert(*name, value);
        } else {
            request.headers_mut().append(*name, value);
        }
    }
    let socket = TcpStream::connect(at).unwrap();
    socket.set_read_timeout(Some(PATIENCE)).unwrap();
    match tungstenite::client(request, socket) {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::HandshakeError::Failure(error)) => Err(error),
        Err(_) => panic!("рукопожатие прервалось"),
    }
}

fn status(shaken: Result<Socket, Error>) -> StatusCode {
    match shaken {
        Err(Error::Http(response)) => response.status(),
        other => panic!("ждали отказа HTTP: {other:?}"),
    }
}

fn say(socket: &mut Socket, message: Value) {
    socket.send(Message::text(message.to_string())).unwrap();
}

/// Следующее сообщение ядра; `None` — связь закончилась.
fn hear(socket: &mut Socket) -> Option<Value> {
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => return Some(serde_json::from_str(&text).unwrap()),
            Ok(Message::Close(_)) | Err(Error::ConnectionClosed | Error::AlreadyClosed) => {
                return None;
            }
            Ok(_) => {}
            Err(Error::Io(error))
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ) =>
            {
                return None;
            }
            Err(Error::Protocol(_)) => return None,
            Err(error) => panic!("{error}"),
        }
    }
}

fn knock(name: &str, secret: &str) -> Value {
    json!({ "type": "knock", "connector": name, "secret": secret })
}

fn hello() -> Value {
    json!({ "type": "hello", "version": VERSION, "name": "By hand" })
}

/// Представляется правильно и слышит приветствие.
fn come_in(at: SocketAddr, name: &str, headers: &[(&'static str, &str)]) -> Socket {
    let mut socket = shake(at, "/", headers).unwrap();
    say(&mut socket, knock(name, secret_of(name).reveal()));
    say(&mut socket, hello());
    let welcome = hear(&mut socket).unwrap();
    assert_eq!(welcome["type"], "welcome", "{welcome}");
    socket
}

fn situation(id: u64) -> Value {
    json!({ "type": "request", "id": id, "do": "situation" })
}

fn marking(id: u64, revision: u64, at: f64) -> Value {
    json!({
        "type": "request", "id": id, "do": "edit", "operation": format!("by-hand-{id}"),
        "place": { "variant": 1 }, "expected": revision,
        "commands": [{ "op": "marker.add", "input": { "at": format!("{at}s") } }],
    })
}

fn reason(message: &Value) -> &str {
    message["refusal"]["reason"].as_str().unwrap_or("")
}

fn at_the_table(limits: DoorLimits) -> Bench {
    let mut bench = Bench::with(Setting {
        door: limits,
        ..Setting::default()
    });
    bench.connector("helper", allow(&TO_EDIT));
    bench.connector("other", allow(&TO_EDIT));
    bench
}

/// Чего именно не хватило, по ответу не узнать, а в списке у владельца нет ни секрета, ни выдуманного имени.
#[test]
fn a_wrong_secret_and_an_unknown_connector_look_the_same() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let guess = "guessed-secret-guessed-secret-guessed";
    let right = secret_of("helper");
    let mut answers = Vec::new();
    let mut printed = String::new();
    for (name, secret) in [
        ("helper", guess),
        ("nobody", right.reveal()),
        // Секрет вставили не в то поле.
        (right.reveal(), right.reveal()),
    ] {
        let mut socket = shake(web.address(), "/", &[]).unwrap();
        say(&mut socket, knock(name, secret));
        answers.push(hear(&mut socket).unwrap());
        // Отказанный ещё не ушёл, и владелец видит его в списке — без имени, которым тот назвался.
        printed += &format!("{:?}", bench.door.connections());
        assert_eq!(hear(&mut socket), None, "связь закончена");
    }
    assert_eq!(reason(&answers[0]), "connection.not_admitted");
    assert!(answers.iter().all(|answer| *answer == answers[0]));

    let turned = bench.door.turned_away();
    printed += &format!("{turned:?}");
    for hidden in [guess, right.reveal(), "nobody"] {
        assert!(!printed.contains(hidden), "{printed}");
    }
    let named: Vec<_> = turned.iter().map(|one| (one.why, one.times)).collect();
    assert_eq!(named, [(Why::NotAdmitted, 1), (Why::NotAdmitted, 2)]);
    assert_eq!(turned[0].connector.as_ref().unwrap().as_str(), "helper");
    assert_eq!(turned[1].connector, None);
}

/// Браузер называет страницу сам, и соврать она не может. Чужой странице рукопожатия не дают вовсе.
#[test]
fn a_page_that_is_not_in_the_pass_does_not_get_in() {
    let mut bench = at_the_table(door_limits());
    let own = "http://localhost:5173";
    bench.connector_for("page", allow(&TO_EDIT), &[own]);
    let web = bench.open_web();
    let at = web.address();
    let from = |page| shake(at, "/", &[("Origin", page)]);
    for foreign in [
        "https://evil.example",
        "null",
        "http://localhost:5174",
        "https://localhost:5173",
        "http://localhost:5173.evil.example",
    ] {
        assert_eq!(status(from(foreign)), StatusCode::FORBIDDEN, "{foreign}");
    }
    let both = [("Origin", own), ("Origin", "https://evil.example")];
    assert_eq!(status(shake(at, "/", &both)), StatusCode::FORBIDDEN);
    let turned = bench.door.turned_away();
    let evil = turned.iter().find_map(|one| one.page.as_ref());
    assert_eq!(evil.unwrap().as_str(), "https://evil.example");

    come_in(at, "page", &[("Origin", own)]);
    // Своя страница с чужим пропуском — тоже чужая.
    let mut stolen = from(own).unwrap();
    say(&mut stolen, knock("helper", secret_of("helper").reveal()));
    let refused = hear(&mut stolen).unwrap();
    assert_eq!(reason(&refused), "connection.not_admitted");
}

/// Чужой сайт показал своё имя на этот компьютер: страница и адрес для браузера «свои», а имя хоста выдаёт.
#[test]
fn a_foreign_host_name_is_refused_even_without_a_page() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let port = web.address().port();
    let named = |host: &str| shake(web.address(), "/", &[("Host", host)]);
    let foreign = [
        format!("evil.example:{port}"),
        "evil.example".to_owned(),
        "127.0.0.1".to_owned(),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        format!("127.0.0.1.evil.example:{port}"),
    ];
    for host in foreign {
        assert_eq!(status(named(&host)), StatusCode::FORBIDDEN, "{host}");
    }
    for host in ["127.0.0.1", "localhost", "LOCALHOST", "[::1]"] {
        named(&format!("{host}:{port}")).unwrap();
    }
    assert_eq!(bench.door.turned_away()[0].why, Why::ForeignHost);
}

/// Секрет в адресе остался бы в истории браузера, поэтому адрес у двери один, и добавить к нему нечего.
#[test]
fn the_address_takes_no_words() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    for path in ["/?secret=1", "/?", "/api", "//"] {
        let shaken = shake(web.address(), path, &[]);
        assert_eq!(status(shaken), StatusCode::NOT_FOUND, "{path}");
    }
    let mut browser = TcpStream::connect(web.address()).unwrap();
    let host = web.address();
    write!(browser, "GET / HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 426 "), "{answer}");
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let length = format!("Content-Length: {}", body.len());
    assert!(head.contains(&length), "{answer}");
    assert!(!answer.contains("Access-Control"), "{answer}");
}

/// Пропуск отобрали — связь рвётся здесь же, даже если права в ядре остались прежними. Остальных это не касается.
#[test]
fn a_connection_without_its_pass_is_cut_at_once() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let mut helper = come_in(web.address(), "helper", &[]);
    let mut other = come_in(web.address(), "other", &[]);
    bench.door.set_passes(vec![Pass {
        connector: ConnectorId::new("other").unwrap(),
        secret: SecretPrint::of(&secret_of("other")),
        pages: Vec::new(),
    }]);
    assert_eq!(hear(&mut helper), None);
    say(&mut other, situation(1));
    assert_eq!(hear(&mut other).unwrap()["type"], "situation");
}

/// Прежде чем отказать, дверь берёт у владельца свежий список: и коннектор, и страницу могли завести только что.
#[test]
fn fresh_passes_are_asked_for_before_a_refusal() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let (door, asked) = (bench.door.clone(), Arc::<AtomicU32>::default());
    let count = Arc::clone(&asked);
    bench.door.renew_passes_by(move || {
        count.fetch_add(1, Ordering::SeqCst);
        door.set_passes(vec![Pass {
            connector: ConnectorId::new("helper").unwrap(),
            secret: SecretPrint::of(&secret_of("helper")),
            pages: vec![Origin::new("http://localhost:5173").unwrap()],
        }]);
    });
    bench.door.set_passes(Vec::new());
    come_in(web.address(), "helper", &[]);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // Знакомому список тоже берут свежий: права ему могли поменять, а самого отключить в другой программе.
    come_in(web.address(), "helper", &[]);
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    bench.door.set_passes(Vec::new());
    let page = [("Origin", "http://localhost:5173")];
    come_in(web.address(), "helper", &page);
    // Раз о незнакомой странице из предзапроса и раз о назвавшем секрет.
    assert_eq!(asked.load(Ordering::SeqCst), 4);
    // Кого нет и в свежем, не пускают по-прежнему.
    let foreign = [("Origin", "http://localhost:5174")];
    assert_eq!(
        status(shake(web.address(), "/", &foreign)),
        StatusCode::FORBIDDEN
    );
}

/// Предел стоит раньше разбора и раньше памяти: у чужака он свой, маленький.
#[test]
fn a_huge_message_is_cut_before_it_is_read() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let at = web.address();
    let mut stranger = shake(at, "/", &[]).unwrap();
    let padded = json!({ "type": "knock", "padding": "x".repeat(100_000) });
    say(&mut stranger, padded);
    assert_eq!(reason(&hear(&mut stranger).unwrap()), "message.too_large");
    assert_eq!(hear(&mut stranger), None);

    // Обещали триллион байт и не прислали ни одного.
    let mut promising = come_in(at, "helper", &[]);
    let header = [0x81, 0xff, 0, 0, 1, 0, 0, 0, 0, 0, 1, 2, 3, 4];
    promising.get_mut().write_all(&header).unwrap();
    let refused = hear(&mut promising).unwrap();
    assert_eq!(reason(&refused), "message.too_large");
    assert_eq!(refused["refusal"]["details"]["most_bytes"], 1 << 20);
    assert_eq!(hear(&mut promising), None);

    // Соседу всё равно.
    let mut other = come_in(at, "other", &[]);
    say(&mut other, situation(1));
    assert_eq!(hear(&mut other).unwrap()["type"], "situation");
}

/// Битое сообщение — отказ на него, а не конец разговора.
#[test]
fn a_broken_message_is_answered_and_the_talk_goes_on() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let mut socket = come_in(web.address(), "helper", &[]);
    let nested = "[".repeat(100_000);
    let again = hello().to_string();
    for (broken, id) in [
        ("{", Value::Null),
        (&*nested, Value::Null),
        (r#"{"type":"request","id":7,"do":"fly"}"#, json!(7)),
        (
            r#"{"type":"request","id":8,"do":"read","query":1}"#,
            json!(8),
        ),
        (&*again, Value::Null),
    ] {
        socket.send(Message::text(broken)).unwrap();
        let refused = hear(&mut socket).unwrap();
        assert_eq!(refused["type"], "refused");
        assert_eq!(refused["id"], id, "{refused}");
        assert_eq!(refused["refusal"]["code"], "malformed");
    }
    socket.send(Message::binary(vec![1, 2, 3])).unwrap();
    assert_eq!(reason(&hear(&mut socket).unwrap()), "message.malformed");
    say(&mut socket, situation(9));
    assert_eq!(hear(&mut socket).unwrap()["id"], 9);
}

/// Тысяча подключений одно за другим: половина бросает на полуслове, половина молчит. Дверь помнит лишь столько чужаков,
/// сколько велено, владелец правит, а свой клиент входит.
#[test]
fn a_crowd_of_strangers_does_not_lock_the_door() {
    let limits = DoorLimits {
        greet_within: Duration::from_millis(300),
        ..door_limits()
    };
    let bench = at_the_table(limits);
    let web = bench.open_web();
    let at = web.address();
    let mut silent = Vec::new();
    let before = bench.markers();
    for number in 0..1000 {
        let mut stranger = TcpStream::connect(at).unwrap();
        if number % 2 == 0 {
            // Дверь могла уже отказать: тогда писать некуда.
            let _ = stranger.write_all(b"GET / HTTP/1.1\r\nHo");
        } else {
            silent.push(stranger);
        }
        if number % 100 == 0 {
            bench.owner_marks(f64::from(number) / 100.0 + 0.5);
        }
        assert!(bench.door.connections().len() <= limits.strangers);
    }
    assert_eq!(bench.markers(), before + 10);
    let crowded = bench.door.turned_away();
    assert!(
        crowded
            .iter()
            .any(|one| one.why == Why::Crowded && one.times > 100)
    );
    wait("чужаки ушли", || {
        bench.door.connections().is_empty()
    });
    come_in(at, "helper", &[]);
    drop(silent);
}

/// Кто тянет приветствие по байту, тому срок один на всё, а не на каждый байт.
#[test]
fn a_greeting_drawn_out_byte_by_byte_runs_out_of_time() {
    let limits = DoorLimits {
        greet_within: Duration::from_millis(200),
        ..door_limits()
    };
    let bench = at_the_table(limits);
    let web = bench.open_web();
    let mut slow = shake(web.address(), "/", &[]).unwrap();
    // Кадр обещает сто байт, а приходят они по одному.
    slow.get_mut()
        .write_all(&[0x81, 0x80 | 100, 0, 0, 0, 0])
        .unwrap();
    let mut dripping = slow.get_mut().try_clone().unwrap();
    let dripping = std::thread::spawn(move || {
        while dripping.write_all(b" ").is_ok() {
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    assert_eq!(
        reason(&hear(&mut slow).unwrap()),
        "connection.greeting_late"
    );
    // Дверь после отказа закрывает связь сама. Успела раньше — macOS отвечает, что закрывать уже нечего.
    if let Err(error) = slow.get_mut().shutdown(Shutdown::Both) {
        assert_eq!(error.kind(), ErrorKind::NotConnected, "{error}");
    }
    dripping.join().unwrap();
    assert_eq!(bench.door.turned_away()[0].why, Why::Late);
}

/// Клиент подписался и перестал читать. Правки владельца идут дальше, сосед слышит их все, а с молчуном через срок рвут связь.
#[test]
fn a_client_that_does_not_read_holds_nobody() {
    let limits = DoorLimits {
        stalled_after: Duration::from_millis(300),
        ..door_limits()
    };
    let bench = at_the_table(limits);
    let web = bench.open_web();
    let subscribe =
        |id| json!({ "type": "request", "id": id, "do": "subscribe", "topics": ["document"] });
    let mut deaf = come_in(web.address(), "helper", &[]);
    let mut other = come_in(web.address(), "other", &[]);
    for socket in [&mut deaf, &mut other] {
        say(socket, subscribe(1));
        assert_eq!(hear(socket).unwrap()["type"], "subscribed");
    }
    // Ответы на это занимают мегабайты, а читать их никто не будет: буферы системы кончатся.
    deaf.get_ref()
        .set_write_timeout(Some(Duration::from_millis(50)))
        .unwrap();
    for id in 2..2000 {
        let asked = json!({ "type": "request", "id": id, "do": "capabilities" });
        if deaf.send(Message::text(asked.to_string())).is_err() {
            break;
        }
    }
    let before = bench.markers();
    for second in 0..50 {
        bench.owner_marks(f64::from(second) + 0.25);
    }
    assert_eq!(bench.markers(), before + 50);
    let mut heard = 0;
    while heard < 50 {
        let news = hear(&mut other).unwrap();
        heard += usize::from(news["event"] == "edited");
        assert_ne!(news["type"], "gap");
    }
    let is_here = |name: &str| {
        let connections = bench.door.connections();
        let mut named = connections.iter().filter_map(|one| one.connector.as_ref());
        named.any(|connector| connector.as_str() == name)
    };
    wait("молчуна отключили", || !is_here("helper"));
    assert!(is_here("other"));
}

/// Живой, но молчащий клиент остаётся: он отвечает на проверку связи. Мёртвый — нет.
#[test]
fn silence_is_checked_before_the_line_is_cut() {
    let limits = DoorLimits {
        silence: Duration::from_millis(100),
        ..door_limits()
    };
    let bench = at_the_table(limits);
    let web = bench.open_web();
    let dead = come_in(web.address(), "helper", &[]);
    let mut alive = come_in(web.address(), "other", &[]);
    let id = |bench: &Bench| {
        let connections = bench.door.connections();
        let clients = connections.into_iter().filter_map(|one| one.client);
        clients.collect::<Vec<_>>()
    };
    assert_eq!(id(&bench).len(), 2);
    let reading = std::thread::spawn(move || {
        // Ответ на проверку уходит, пока читают.
        let news = hear(&mut alive);
        (alive, news)
    });
    wait("мёртвого отключили", || {
        id(&bench).len() == 1
    });
    std::thread::sleep(limits.silence * 5);
    assert_eq!(id(&bench).len(), 1);
    // Живого ещё слышно: ему есть что сказать на прощание.
    let client = id(&bench)[0];
    bench.session.expel(bench.window, client).unwrap();
    let (_alive, last) = reading.join().unwrap();
    assert_eq!(reason(&last.unwrap()), "connection.closed");
    drop(dead);
}

/// Просьбы, присланные пачкой, исполняются и отвечаются по порядку, сколько бы их ни было сверх предела.
#[test]
fn answers_come_in_the_order_of_requests() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let mut socket = come_in(web.address(), "helper", &[]);
    let revision = bench.host.revision().0;
    let before = bench.markers();
    for id in 1..=100 {
        if id % 2 == 0 {
            say(&mut socket, situation(id));
        } else {
            say(&mut socket, marking(id, revision, id as f64 / 10.0));
        }
    }
    let mut seen = revision;
    for id in 1..=100 {
        let answer = hear(&mut socket).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        if id % 2 == 0 {
            // Чтение видит правку, посланную перед ним.
            assert_eq!(answer["situation"]["revision"], seen);
        } else {
            seen = answer["receipt"]["revision"].as_u64().unwrap();
        }
    }
    assert_eq!(bench.markers(), before + 50);
}

#[test]
fn a_closed_door_frees_the_port_and_cuts_those_inside() {
    let bench = at_the_table(door_limits());
    let web = bench.open_web();
    let at = web.address();
    let mut inside = come_in(at, "helper", &[]);
    let ways: Vec<Way> = bench.door.connections().iter().map(|one| one.way).collect();
    assert_eq!(ways, [Way::Web]);
    drop(web);
    assert_eq!(hear(&mut inside), None);
    assert!(TcpStream::connect(at).is_err());
    wait("дверь пуста", || {
        bench.door.connections().is_empty()
    });
}
