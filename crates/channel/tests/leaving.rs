//! Клиент ушёл посреди долгого ответа. Тот, кто отвечает, занят расчётом и сам этого не заметит: перестать ему велит читатель.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tungstenite::Message;

/// Ушедшего замечают намного раньше. Сам расчёт длится [`PATIENCE`], вшестеро дольше.
const SOON: Duration = Duration::from_secs(10);

/// Считает долго и смотрит, ждут ли ещё ответа.
#[derive(Default)]
struct Slow {
    begun: AtomicUsize,
    stopped: AtomicUsize,
}

impl Slow {
    fn wait(what: &str, count: &AtomicUsize, expected: usize) {
        let until = Instant::now() + SOON;
        while count.load(Ordering::SeqCst) < expected {
            assert!(Instant::now() < until, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_until_begun(&self) {
        Self::wait("расчёт начат", &self.begun, 1);
    }

    fn wait_until_stopped(&self) {
        Self::wait("расчёт брошен", &self.stopped, 1);
    }
}

impl Resources for Slow {
    /// `{"takes_ms": N}` — сколько считать.
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let takes = wanted.input["takes_ms"].as_u64().map(Duration::from_millis);
        let delivery = wanted.deliveries[0];
        let revision = wanted.frozen.revision;
        Ok(Prepared::new(4, move |stop: &Arc<AtomicBool>| {
            self.begun.fetch_add(1, Ordering::SeqCst);
            let until = Instant::now() + takes.unwrap_or(PATIENCE);
            while Instant::now() < until {
                if stop.load(Ordering::SeqCst) {
                    self.stopped.fetch_add(1, Ordering::SeqCst);
                    return Err(Refusal::new(RefusalCode::Unavailable));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(Supply {
                offer: Offer {
                    variant: VariantId(1),
                    revision,
                    shape: ResourceShape::Buffer {
                        bytes: 4,
                        stride: 4,
                        meaning: "test".to_owned(),
                    },
                    delivery,
                    cost: CopyCost {
                        bytes: 4,
                        ..CopyCost::default()
                    },
                    is_draft: false,
                    inputs: String::new(),
                    lacking: Vec::new(),
                    keep_for: PATIENCE,
                },
                resource: Arc::new(LentBytes(vec![0; 4].into())),
            })
        }))
    }
}

fn table() -> (Bench, Arc<Slow>) {
    let slow = Arc::<Slow>::default();
    let mut bench = Bench::with(Setting {
        resources: slow.clone(),
        ..Setting::default()
    });
    let mut rights = TO_EDIT.to_vec();
    rights.push(Right::ReadFrames);
    bench.connector("helper", allow(&rights));
    (bench, slow)
}

fn greeting() -> [Value; 2] {
    [
        json!({ "type": "knock", "connector": "helper", "secret": secret_of("helper").reveal() }),
        json!({
            "type": "hello", "version": VERSION, "name": "By hand", "deliveries": ["raw"],
        }),
    ]
}

fn frame(id: u64, input: &Value) -> Value {
    json!({
        "type": "request", "id": id, "do": "acquire", "resource": "project.frame",
        "input": input, "place": { "variant": 1 },
    })
}

mod local {
    use super::{common::caller::Caller, *};
    use std::io::Read as _;

    fn marking(id: u64, bench: &Bench) -> Value {
        json!({
            "type": "request", "id": id, "do": "edit", "operation": format!("leaving-{id}"),
            "place": { "variant": 1 }, "expected": bench.host.revision(),
            "commands": [{ "op": "marker.add", "input": { "at": format!("{id}.3s") } }],
        })
    }

    fn come_in(local: &channel::LocalDoor) -> BufReader<Caller> {
        let mut socket = BufReader::new(Caller::come(local));
        say(&mut socket, &greeting());
        assert_eq!(hear(&mut socket)["type"], "welcome");
        socket
    }

    fn say(socket: &mut BufReader<Caller>, messages: &[Value]) {
        // Одним куском: россыпь мелких записей заняла бы всё место в сокете, и писавший ждал бы, пока её прочитают.
        let lines: String = messages.iter().map(|own| format!("{own}\n")).collect();
        socket.get_mut().write_all(lines.as_bytes()).unwrap();
    }

    fn hear(socket: &mut BufReader<Caller>) -> Value {
        let mut line = String::new();
        socket.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// Программа прислала правку, попросила кадр и упала. Правка исполнена, а кадр бросают на полпути и второго не начинают.
    #[test]
    fn a_program_that_vanished_stops_its_frame_and_keeps_its_edit() {
        let (bench, slow) = table();
        let before = bench.markers();
        let local = bench.open_local();
        let mut socket = come_in(&local);
        let asked = [
            marking(1, &bench),
            frame(2, &json!({})),
            frame(3, &json!({})),
        ];
        say(&mut socket, &asked);
        slow.wait_until_begun();
        drop(socket);
        slow.wait_until_stopped();
        bench.wait("правка исполнена", || {
            bench.markers() == before + 1
        });
        assert!(bench.door.wait_until_empty(SOON));
        assert_eq!(
            slow.begun.load(Ordering::SeqCst),
            1,
            "начали кадр для ушедшего"
        );
    }

    /// Просьб прислано больше, чем берут вперёд: канала в это время не читают, но об уходе всё равно узнают.
    #[test]
    fn a_program_that_asked_for_too_much_is_noticed_too() {
        let (bench, slow) = table();
        let local = bench.open_local();
        let mut socket = come_in(&local);
        let many: Vec<Value> = (1..=20).map(|id| frame(id, &json!({}))).collect();
        say(&mut socket, &many);
        slow.wait_until_begun();
        drop(socket);
        slow.wait_until_stopped();
        assert!(bench.door.wait_until_empty(SOON));
        assert_eq!(slow.begun.load(Ordering::SeqCst), 1);
    }

    /// Сценарий оболочки сказал всё и закрыл свою половину, но ответа ждёт: его дождётся.
    #[cfg(unix)]
    #[test]
    fn a_program_that_only_finished_speaking_gets_its_answer() {
        let (bench, slow) = table();
        let local = bench.open_local();
        let mut socket = come_in(&local);
        say(&mut socket, &[frame(1, &json!({ "takes_ms": 300 }))]);
        socket.get_ref().finish_speaking();
        assert_eq!(hear(&mut socket)["type"], "lease");
        assert_eq!(slow.stopped.load(Ordering::SeqCst), 0);
        drop(socket);
        assert!(bench.door.wait_until_empty(SOON));
    }

    /// Дверь прощается, пока программе ещё считают кадр. Обо всём, что случилось до этого мига, она услышит, сколько бы новостей ни
    /// накопилось, и ждать, пока она уйдёт сама, никто не станет. А тот, кому считают слишком долго, держит дверь не дольше срока.
    #[test]
    fn a_parting_door_tells_the_last_news() {
        // Больше, чем рассказывают за один раз.
        const EDITS: usize = 100;
        let (bench, slow) = table();
        let local = bench.open_local();
        let come_in_and_ask = |input: Value| {
            let mut socket = come_in(&local);
            let subscribe =
                json!({ "type": "request", "id": 1, "do": "subscribe", "topics": ["document"] });
            let begun = slow.begun.load(Ordering::SeqCst);
            say(&mut socket, &[subscribe, frame(2, &input)]);
            Slow::wait("расчёт начат", &slow.begun, begun + 1);
            socket
        };
        let mut socket = come_in_and_ask(json!({ "takes_ms": 200 }));
        for number in 0..EDITS {
            bench.owner_marks(f64::from(u32::try_from(number).unwrap()));
        }
        // Слушает она, пока с ней прощаются: сколько поместится непрочитанным, решает система, и на macOS это восемь килобайт.
        let listening = std::thread::spawn(move || {
            let mut said = String::new();
            socket.read_to_string(&mut said).map(|_| said)
        });
        bench.door.part_with_all(SOON);
        let said = listening.join().unwrap().unwrap();
        assert_eq!(said.matches("\"edited\"").count(), EDITS, "{said}");

        // Ожидание даже по секунде на каждого сюда не поместится.
        let began = Instant::now();
        for _ in 0..12 {
            let _silent = come_in(&local);
            bench.door.part_with_all(SOON);
        }
        assert!(began.elapsed() < SOON, "ждали, пока клиент закроет сам");

        let _socket = come_in_and_ask(json!({}));
        let began = Instant::now();
        bench.door.part_with_all(Duration::from_millis(50));
        assert!(began.elapsed() < SOON, "ждали того, кому ещё считают");
        slow.wait_until_stopped();
    }

    /// Просьб больше, чем берут вперёд, и ни одной не закончено, но программа на месте: ей ответят на все, по порядку.
    #[test]
    fn a_program_that_waits_for_many_answers_gets_them_all() {
        let (bench, slow) = table();
        let local = bench.open_local();
        let mut socket = come_in(&local);
        let many: Vec<Value> = (1..=20)
            .map(|id| frame(id, &json!({ "takes_ms": 30 })))
            .collect();
        say(&mut socket, &many);
        for id in 1..=20 {
            let answer = hear(&mut socket);
            assert_eq!(answer["id"], id, "{answer}");
        }
        assert_eq!(slow.stopped.load(Ordering::SeqCst), 0);
    }

    /// Связь рвёт владелец, пока для программы считают кадр: считать перестают, а программа узнаёт о конце.
    #[test]
    fn a_cut_line_stops_its_frame() {
        let (bench, slow) = table();
        let local = bench.open_local();
        let mut socket = come_in(&local);
        say(&mut socket, &[frame(1, &json!({}))]);
        slow.wait_until_begun();
        bench.door.end_all();
        slow.wait_until_stopped();
        let mut last = String::new();
        let end = socket.read_line(&mut last);
        assert!(end.is_err() || last.is_empty(), "{last}");
        assert!(bench.door.wait_until_empty(SOON));
    }
}

/// Страницу закрыли, не попрощавшись, или попрощавшись как следует: разницы нет.
#[test]
fn a_page_that_left_stops_its_frame() {
    for says_goodbye in [false, true] {
        let (bench, slow) = table();
        let web = bench.open_web();
        let line = TcpStream::connect(web.address()).unwrap();
        let address = format!("ws://{}/", web.address());
        let (mut socket, _) = tungstenite::client(address, line).unwrap();
        for message in greeting() {
            socket.send(Message::text(message.to_string())).unwrap();
        }
        assert!(socket.read().unwrap().to_string().contains("welcome"));
        let asked = frame(1, &json!({}));
        socket.send(Message::text(asked.to_string())).unwrap();
        slow.wait_until_begun();
        if says_goodbye {
            socket.close(None).unwrap();
            socket.flush().unwrap();
            slow.wait_until_stopped();
        }
        drop(socket);
        slow.wait_until_stopped();
        assert!(bench.door.wait_until_empty(SOON));
    }
}

/// Поток, который дала программа, так и не закрыли: его читатель спит вечно. Сессию он не держит — отключились, закрыли редактор, и
/// всё, что у неё было, освободилось.
#[test]
fn a_reader_that_never_wakes_does_not_keep_the_session() {
    let (bench, slow) = table();
    let (from, mut asks) = std::io::pipe().unwrap();
    let (answers, to) = std::io::pipe().unwrap();
    let door = bench.door.clone();
    let connector = ConnectorId::new("helper").unwrap();
    let talk = std::thread::spawn(move || door.converse(from, to, connector));
    let [_, hello] = greeting();
    writeln!(asks, "{hello}").unwrap();
    let mut welcome = String::new();
    BufReader::new(answers).read_line(&mut welcome).unwrap();
    bench.door.end_all();
    talk.join().unwrap().unwrap();
    drop(bench);
    // Ресурсы держала одна сессия: осталась только наша ссылка.
    let until = Instant::now() + SOON;
    while Arc::strong_count(&slow) > 1 {
        assert!(Instant::now() < until, "сессию держит спящий читатель");
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(asks);
}

/// Связь рвёт владелец. Поток, который дала программа, прервать нечем, но считать для него всё равно перестают.
#[test]
fn a_cut_line_stops_its_frame_even_over_streams() {
    let (bench, slow) = table();
    let (from, mut asks) = std::io::pipe().unwrap();
    let (answers, to) = std::io::pipe().unwrap();
    let door = bench.door.clone();
    let connector = ConnectorId::new("helper").unwrap();
    let talk = std::thread::spawn(move || door.converse(from, to, connector));
    let [_, hello] = greeting();
    writeln!(asks, "{hello}\n{}", frame(1, &json!({}))).unwrap();
    let mut welcome = String::new();
    BufReader::new(answers).read_line(&mut welcome).unwrap();
    slow.wait_until_begun();
    bench.door.end_all();
    slow.wait_until_stopped();
    assert!(bench.door.wait_until_empty(SOON));
    talk.join().unwrap().unwrap();
}
