//! Чтения, на которые отвечает программа: их видно в списке, права у них свои, а ответ приходит страницами.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, MAIN, film, settings};
use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const LOG: &str = "test.log";
const BROKEN: &str = "test.broken";

/// Журнал из ста чисел.
#[derive(Default)]
struct Log {
    read: AtomicUsize,
}

fn described(id: &str, right: Right) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Query,
        summary: "Числа по порядку.".to_owned(),
        input: json!({ "type": "object" }),
        output: json!({ "type": "array" }),
        rights: vec![right],
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: Vec::new(),
    }
}

impl Readings for Log {
    fn list(&self) -> Vec<Capability> {
        vec![
            described(LOG, Right::ReadTelemetry),
            described(BROKEN, Right::ReadTelemetry),
        ]
    }

    fn ready(&self, query: &str) -> Result<(), Refusal> {
        match query {
            BROKEN => Err(Refusal::new(RefusalCode::Unavailable)),
            _ => Ok(()),
        }
    }

    fn read(&self, query: &str, _: &Value, page: Option<&Page>) -> Result<Reading, Refusal> {
        assert!(!is_under_lock());
        assert_ne!(query, BROKEN, "упала намеренно");
        self.read.fetch_add(1, Ordering::SeqCst);
        let from: usize = page
            .and_then(|page| page.after.as_deref())
            .map_or(0, |after| after.parse().unwrap());
        let most = page.map_or(100, |page| page.most as usize);
        let to = (from + most).min(100);
        Ok(Reading {
            items: (from..to).collect(),
            next: (to < 100).then(|| to.to_string()),
        })
    }
}

fn desk(log: &Arc<Log>) -> Desk {
    let log = Arc::clone(log);
    Desk::on(film(), settings(), |own| Ports {
        readings: log,
        ..own
    })
}

fn read(client: &Client, query: &str, after: Option<String>) -> Result<PageOf, Refusal> {
    let request = Request::Read(Read {
        query: query.to_owned(),
        input: json!({}),
        place: Place::root(MAIN),
        state: DocumentState::Confirmed,
        at: None,
        page: Some(Page { most: 40, after }),
    });
    match client.ask(request) {
        ServerMessage::Page { page, .. } => Ok(page),
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали страницы: {other:?}"),
    }
}

#[test]
fn a_reading_of_the_program_comes_in_pages() {
    let desk = desk(&Arc::default());
    let ann = desk.join("ann", vec![allow(Right::ReadTelemetry)]);
    let mut numbers: Vec<u64> = Vec::new();
    let mut after = None;
    loop {
        let page = read(&ann, LOG, after).unwrap();
        assert_eq!(page.revision, desk.revision());
        let items: Vec<u64> = serde_json::from_value(page.items).unwrap();
        assert!(items.len() <= 40);
        numbers.extend(items);
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert_eq!(numbers, (0..100).collect::<Vec<_>>());
}

/// Права у чтения программы свои. Без них программу и не спрашивают.
#[test]
fn a_reading_without_its_right_never_reaches_the_program() {
    let log = Arc::<Log>::default();
    let desk = desk(&log);
    let ann = desk.join("ann", vec![allow(Right::ReadProject)]);
    let refused = (RefusalCode::Forbidden, reasons::NOT_GRANTED.to_owned());
    assert_eq!(code(read(&ann, LOG, None)), refused);
    assert_eq!(log.read.load(Ordering::SeqCst), 0);
}

#[test]
fn readings_and_resources_are_listed_and_say_whether_they_are_ready() {
    struct Frames;
    impl Resources for Frames {
        fn list(&self) -> Vec<Capability> {
            vec![Capability {
                kind: CapabilityKind::Resource,
                ..described("test.frame", Right::ReadFrames)
            }]
        }

        fn ready(&self, _: &str) -> Result<(), Refusal> {
            Err(Refusal::new(RefusalCode::Unavailable))
        }

        fn supply(&self, _: &Wanted<'_>) -> Result<Supply, Refusal> {
            Err(Refusal::new(RefusalCode::Unavailable))
        }
    }
    let desk = Desk::on(film(), settings(), |own| Ports {
        readings: Arc::<Log>::default(),
        resources: Arc::new(Frames),
        ..own
    });
    let ann = desk.editor("ann");
    let ServerMessage::Capabilities { list, .. } = ann.ask(Request::Capabilities) else {
        panic!("ждали списка");
    };
    let kinds: Vec<_> = list
        .iter()
        .filter(|own| own.id.starts_with("test."))
        .map(|own| (own.id.as_str(), own.kind))
        .collect();
    let expected = [
        ("test.frame", CapabilityKind::Resource),
        (LOG, CapabilityKind::Query),
        (BROKEN, CapabilityKind::Query),
    ];
    assert_eq!(kinds, expected);
    let ask = Ask {
        place: Place::root(MAIN),
        operations: vec![LOG.to_owned(), BROKEN.to_owned(), "test.frame".to_owned()],
        objects: Vec::new(),
        at: None,
    };
    let ServerMessage::Availability { list, .. } = ann.ask(Request::Availability(ask)) else {
        panic!("ждали доступности");
    };
    assert_eq!(list[LOG], Availability::Ready);
    assert!(matches!(list[BROKEN], Availability::Refused(_)));
    assert!(matches!(list["test.frame"], Availability::Refused(_)));
}

/// Упавшее чтение программы — отказ, а не падение ядра.
#[test]
fn a_reading_that_crashes_is_a_refusal() {
    let desk = desk(&Arc::default());
    let ann = desk.editor("ann");
    assert!(read(&ann, BROKEN, None).is_err());
    assert!(!desk.host.is_damaged());
    assert!(read(&ann, LOG, None).is_ok());
}
