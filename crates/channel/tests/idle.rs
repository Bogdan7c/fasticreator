//! Неактивный канал не опрашивает и не тратит процессор: открытая дверь без гостей и гости, которые молчат, спят до первого
//! слова. Проверяется по тому, что говорит сама система о потоках двери, а не по времени, поэтому занятая машина не мешает:
//! спящий поток не будят, как бы она ни была занята.
//!
//! Проверка в этой программе одна: потоки соседних проверок считались бы вместе с потоками двери.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{caller::Caller, *};
use protocol::*;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{BufRead as _, BufReader, Write as _},
    net::TcpStream,
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest};

/// Столько тишины подряд значит, что все уже уснули после приветствий.
const QUIET: Duration = Duration::from_millis(300);
/// А столько дверь должна молчать после этого. Любой опрос чаще раза в секунду успел бы себя выдать.
const WATCHED: Duration = Duration::from_millis(1500);
/// Дольше этого тишины не ждут: проверка обязана упасть, а не зависнуть.
const SETTLES_WITHIN: Duration = Duration::from_secs(30);

/// Сколько раз поток засыпал и вытеснялся и сколько тактов процессора он потратил.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Work {
    switches: u64,
    ticks: u64,
}

fn threads() -> BTreeSet<u32> {
    let listed = std::fs::read_dir("/proc/self/task").unwrap();
    listed
        .map(|entry| {
            let name = entry.unwrap().file_name();
            name.to_str().unwrap().parse().unwrap()
        })
        .collect()
}

/// `None` — поток уже кончился.
fn work_of(thread: u32) -> Option<Work> {
    let read = |file: &str| std::fs::read_to_string(format!("/proc/self/task/{thread}/{file}"));
    let status = read("status").ok()?;
    let switches = status
        .lines()
        .filter(|line| line.contains("ctxt_switches:"))
        .map(|line| {
            line.split_whitespace()
                .last()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        })
        .sum();
    let stat = read("stat").ok()?;
    // Имя потока в скобках может содержать пробелы, поэтому поля считают после него: такты в своём режиме и в системном.
    let fields: Vec<_> = stat.rsplit_once(") ")?.1.split(' ').collect();
    let ticks = fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap();
    Some(Work { switches, ticks })
}

fn work_of_all(all: &BTreeSet<u32>) -> BTreeMap<u32, Work> {
    let own = all
        .iter()
        .filter_map(|thread| Some((*thread, work_of(*thread)?)));
    own.collect()
}

/// Ждёт, пока все потоки двери не проспят [`QUIET`] подряд.
fn wait_until_quiet(own: &BTreeSet<u32>) {
    let deadline = Instant::now() + SETTLES_WITHIN;
    loop {
        let before = work_of_all(own);
        std::thread::sleep(QUIET);
        let after = work_of_all(own);
        if before == after {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "потоки двери не засыпают: {before:?} против {after:?}"
        );
    }
}

fn greeting(name: &str) -> [Value; 2] {
    [
        json!({ "type": "knock", "connector": name, "secret": secret_of(name).reveal() }),
        json!({ "type": "hello", "version": VERSION, "name": "Quiet" }),
    ]
}

#[test]
fn an_idle_door_neither_polls_nor_spends_the_processor() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    bench.connector_for("page", allow(&TO_EDIT), &["http://localhost:5173"]);
    let before = threads();
    let local = bench.open_local();
    let web = bench.open_web();

    // Гость у локального канала: постучался, поздоровался, подписался и молчит.
    let mut script = BufReader::new(Caller::come(&local));
    let subscribe = json!({
        "type": "request", "id": 1, "do": "subscribe", "topics": ["document"],
    });
    let [knock, hello] = greeting("helper");
    write!(script.get_mut(), "{knock}\n{hello}\n{subscribe}\n").unwrap();
    for expected in ["welcome", "subscribed"] {
        let mut line = String::new();
        script.read_line(&mut line).unwrap();
        assert!(line.contains(expected), "{line}");
    }
    // И страница у веб-канала.
    let address = web.address();
    let mut request = format!("ws://{address}/").into_client_request().unwrap();
    let headers = request.headers_mut();
    headers.insert("origin", "http://localhost:5173".parse().unwrap());
    let stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let (mut page, _) = tungstenite::client(request, stream).unwrap();
    for said in greeting("page") {
        page.send(Message::text(said.to_string())).unwrap();
    }
    let welcome = page.read().unwrap();
    assert!(welcome.to_text().unwrap().contains("welcome"), "{welcome}");

    let own: BTreeSet<_> = threads().difference(&before).copied().collect();
    // Два слушателя и хотя бы по потоку на гостя: иначе считать было бы нечего и проверка ничего не сказала бы.
    assert!(own.len() >= 4, "{own:?}");
    wait_until_quiet(&own);
    let before = work_of_all(&own);
    std::thread::sleep(WATCHED);
    assert_eq!(work_of_all(&own), before, "молчащая дверь не работает");

    // Дверь не заснула насмерть: на слово она отвечает сразу.
    bench.owner_marks(1.0);
    let mut event = String::new();
    script.read_line(&mut event).unwrap();
    assert!(event.contains("edited"), "{event}");
}
