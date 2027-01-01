//! Чтения, на которые отвечает программа: их видно в списке, права у них свои, а ответ приходит страницами.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Client, Counted, Desk, MAIN, film, settings};
use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

const LOG: &str = "test.log";
const BROKEN: &str = "test.broken";

/// Журнал из ста чисел.
#[derive(Default)]
struct Log {
    read: AtomicUsize,
    /// По какой версии документа спросили в последний раз.
    revision: AtomicU64,
}

fn described(id: &str, right: Right) -> Capability {
    Capability {
        id: id.to_owned(),
        kind: CapabilityKind::Query,
        summary: "Числа по порядку.".to_owned(),
        input: json!({ "type": "object" }),
        output: json!({ "type": "array" }),
        rights: vec![right],
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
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

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let ReadingAsked { query, page, .. } = *asked;
        assert!(!is_under_lock());
        assert_ne!(query, BROKEN, "упала намеренно");
        self.read.fetch_add(1, Ordering::SeqCst);
        self.revision
            .store(asked.frozen.revision.0, Ordering::SeqCst);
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

/// Имя у чтения одно на весь словарь. Занято оно языком документа, самой сессией или соседним чтением — сессия с такой программой не открывается: иначе отвечал бы тот,
/// кого спросили первым, а о другом никто бы не узнал.
#[test]
fn a_reading_never_takes_a_name_already_given() {
    struct Named(&'static [&'static str]);
    impl Readings for Named {
        fn list(&self) -> Vec<Capability> {
            let names = self.0.iter();
            names
                .map(|name| described(name, Right::ReadTelemetry))
                .collect()
        }

        fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
            unreachable!("до чтения не дошло")
        }
    }
    let opens = |names| {
        let ports = Ports {
            clock: Arc::new(SystemClock::started_now()),
            files: Arc::new(DiskFiles),
            identities: Arc::new(Counted::default()),
            actions: Arc::new(NothingHere),
            resources: Arc::new(NothingHere),
            readings: Arc::new(Named(names)),
        };
        let name = SessionId::new("run-1").unwrap();
        let host = Host::open_session(name, Opened::new(film()), settings(), ports);
        host.map(|_| ()).map_err(|refusal| {
            assert_eq!(refusal.reason.as_deref(), Some(reasons::QUERY_NAMED_TWICE));
            refusal.details["query"].as_str().unwrap().to_owned()
        })
    };
    assert_eq!(opens(&["test.log", "test.other"]), Ok(()));
    let taken: [(&'static [&'static str], &str); 3] = [
        (&["test.log", "project.get"], "project.get"),
        (&["variant.list"], "variant.list"),
        (&["test.log", "test.other", "test.log"], "test.log"),
    ];
    for (names, repeated) in taken {
        assert_eq!(opens(names), Err(repeated.to_owned()));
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

        fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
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

/// Программа отвечает по тому же снимку, по которому проверили права, и чужого адреса ответу не приписывает.
#[test]
fn a_reading_of_the_program_is_about_one_version_and_the_root() {
    let log = Arc::<Log>::default();
    let desk = desk(&log);
    let ann = desk.editor("ann");
    let reading = |change: fn(&mut Read)| {
        let mut read = Read {
            query: LOG.to_owned(),
            input: json!({}),
            place: Place::root(MAIN),
            state: DocumentState::Confirmed,
            at: None,
            page: None,
        };
        change(&mut read);
        ann.ask(Request::Read(read))
    };
    let ServerMessage::Page { page, .. } = reading(|_| {}) else {
        panic!("ждали страницы");
    };
    assert_eq!(log.revision.load(Ordering::SeqCst), page.revision.0);
    let reason = |answer| match answer {
        ServerMessage::Refused { refusal, .. } => refusal.reason.unwrap(),
        other => panic!("ждали отказа: {other:?}"),
    };
    let elsewhere = reading(|read| read.place.sequence = Sequence::Compound(1));
    assert_eq!(*reason(elsewhere), *reasons::ONLY_ROOT);
    let saved = reading(|read| read.state = DocumentState::Saved);
    assert_eq!(*reason(saved), *reasons::ONLY_CONFIRMED);
    assert_eq!(log.read.load(Ordering::SeqCst), 1);
}
