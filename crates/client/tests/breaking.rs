//! Обрывы: просьба, на которую не успели ответить, применяется один раз, клиент возвращается на своё место, а события
//! досказываются без повторов и пропусков.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{
    Client, Dial, Entrance, Error, Line, News, Return, Settings, Web,
    line::{Incoming, NotSent, Outgoing},
    protocol::*,
};
use common::*;
use kernel::{DiskFiles, Rights};
use serde_json::json;
use std::{
    io::{self, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Связь, которая рвётся на первой же квитанции: просьба дошла и исполнена, а ответ пропал.
struct LosesReceipt {
    incoming: Box<dyn Incoming>,
    is_due: Arc<AtomicBool>,
}

impl Incoming for LosesReceipt {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        let is_receipt = matches!(message, Some(ServerMessage::Receipt { .. }));
        if is_receipt && self.is_due.swap(false, Ordering::SeqCst) {
            return Err(ErrorKind::ConnectionReset.into());
        }
        Ok(message)
    }
}

fn losing_a_receipt(line: Line, is_due: &Arc<AtomicBool>) -> Line {
    Line {
        incoming: Box::new(LosesReceipt {
            incoming: line.incoming,
            is_due: Arc::clone(is_due),
        }),
        ..line
    }
}

/// Ответ на правку пропал вместе со связью. Библиотека вернулась и повторила тем же ключом: метка одна.
#[test]
fn an_edit_cut_off_before_its_answer_is_applied_once() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(true));
    let losing = Arc::clone(&is_due);
    let dial = through(Web::at(web.address()), move |line| {
        losing_a_receipt(line, &losing)
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let (id, before) = (helper.id(), bench.markers());
    let receipt = mark(&helper, "2s").unwrap();
    assert!(!is_due.load(Ordering::SeqCst), "квитанция пропала");
    assert!(receipt.repeated, "ответ прежний: {receipt:?}");
    assert_eq!(bench.markers(), before + 1);
    assert_eq!(helper.id(), id, "клиент на своём месте");
    let back = helper.next_news(PATIENCE).unwrap();
    assert_eq!(back, Some(News::Back(Return::SamePlace)));
}

/// То же, но ядро ушедших не помнит. Выдумывать ответ нельзя: что с правкой, неизвестно.
#[test]
fn a_forgotten_client_is_told_that_the_outcome_is_unknown() {
    let mut hub = hub_limits();
    hub.clients.remembered = 0;
    let mut bench = Bench::with(Setting {
        hub,
        ..Setting::default()
    });
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(true));
    let (door, at) = (bench.door.clone(), Web::at(web.address()));
    let dial = move || {
        // Вернись клиент раньше, чем дверь заметит обрыв, ядро отдало бы ему место, с которого он ещё не ушёл.
        wait("прежняя связь закончилась", || {
            door.connections().is_empty()
        });
        at.dial().map(|line| losing_a_receipt(line, &is_due))
    };
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let (id, before) = (helper.id(), bench.markers());
    let unknown = mark(&helper, "2s");
    assert!(
        matches!(unknown, Err(Error::OutcomeUnknown { .. })),
        "{unknown:?}"
    );
    assert_ne!(helper.id(), id);
    let back = helper.next_news(PATIENCE).unwrap();
    assert_eq!(back, Some(News::Back(Return::Anew)));
    // На этот раз она прошла, и перечитать это можно тут же.
    assert_eq!(bench.markers(), before + 1);
    mark(&helper, "3s").unwrap();
}

/// Связь жива, а квитанция пропадает: программа не дождётся её за срок.
struct SwallowsReceipt {
    incoming: Box<dyn Incoming>,
    is_due: Arc<AtomicBool>,
}

impl Incoming for SwallowsReceipt {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        loop {
            let message = self.incoming.receive()?;
            let is_receipt = matches!(message, Some(ServerMessage::Receipt { .. }));
            if !is_receipt || !self.is_due.swap(false, Ordering::SeqCst) {
                return Ok(message);
            }
        }
    }
}

/// Программа, у которой пропадает одна квитанция, когда попросят. Остальные ответы приходят задолго до срока.
fn impatient(bench: &Bench, web: &channel::WebDoor, is_due: &Arc<AtomicBool>) -> Client {
    let (door, at, is_due) = (
        bench.door.clone(),
        Web::at(web.address()),
        Arc::clone(is_due),
    );
    let dial = move || {
        wait("прежняя связь закончилась", || {
            door.connections().is_empty()
        });
        at.dial().map(|line| Line {
            incoming: Box::new(SwallowsReceipt {
                incoming: line.incoming,
                is_due: Arc::clone(&is_due),
            }),
            ..line
        })
    };
    let settings = Settings {
        answer_within: Duration::from_secs(3),
        ..settings("helper")
    };
    Client::connect(dial, entrance("helper"), settings).unwrap()
}

fn marked(client: &Client, at: &str) -> client::Edit {
    let revision = client.situation().unwrap().revision;
    client
        .edit(place(), revision)
        .command("marker.add", json!({ "at": at }))
}

/// Срок вышел, а правка применена. Тот же пакет посылают ещё раз — метка одна, и ответ на неё находится.
#[test]
fn an_edit_sent_again_after_the_time_ran_out_is_applied_once() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(true));
    let helper = impatient(&bench, &web, &is_due);
    let before = bench.markers();
    let edit = marked(&helper, "2s");
    assert!(matches!(edit.send(), Err(Error::TooLate)));
    assert_eq!(bench.markers(), before + 1, "применена, хотя ответа и нет");
    // Копия пакета — тот же пакет.
    assert!(edit.clone().send().unwrap().repeated);
    assert!(edit.send().unwrap().repeated);
    assert_eq!(bench.markers(), before + 1);
    // А дополненный — уже другой: старым ответом за него не отвечают и прежних команд второй раз не применяют.
    let longer = edit.command("marker.add", json!({ "at": "3s" }));
    let refused = longer.send().unwrap_err();
    assert_eq!(refused.reason(), Some("operation.changed"));
    assert_eq!(bench.markers(), before + 1);
}

/// То же, но между посылками ядро нас забыло. Под новым номером прежний ключ ничего не значит, и повтор был бы второй меткой.
#[test]
fn an_edit_in_doubt_is_not_sent_by_another_client() {
    let mut hub = hub_limits();
    hub.clients.remembered = 0;
    let mut bench = Bench::with(Setting {
        hub,
        ..Setting::default()
    });
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(true));
    let helper = impatient(&bench, &web, &is_due);
    let (id, before) = (helper.id(), bench.markers());
    let edit = marked(&helper, "2s");
    assert!(matches!(edit.send(), Err(Error::TooLate)));
    bench.door.end_all();
    // Ответ приходит уже под новым номером.
    helper.situation().unwrap();
    assert_ne!(helper.id(), id);
    for _ in 0..2 {
        let unknown = edit.send();
        assert!(
            matches!(unknown, Err(Error::OutcomeUnknown { .. })),
            "{unknown:?}"
        );
        assert_eq!(bench.markers(), before + 1);
    }
    // Судьба другого пакета известна, и новый номер ему не помеха: применённый не посылают, отказанный применяют.
    let applied = marked(&helper, "3s");
    applied.send().unwrap();
    bench.host.set_rights(
        &ConnectorId::new("helper").unwrap(),
        Rights::read(&DiskFiles, allow(&TO_EDIT[..2])),
    );
    let refused = marked(&helper, "4s");
    assert!(matches!(refused.send(), Err(Error::Refused(_))));
    bench.host.set_rights(
        &ConnectorId::new("helper").unwrap(),
        Rights::read(&DiskFiles, allow(&TO_EDIT)),
    );
    bench.door.end_all();
    helper.situation().unwrap();
    assert!(applied.send().unwrap().repeated);
    assert_eq!(bench.markers(), before + 2);
    refused.send().unwrap();
    assert_eq!(bench.markers(), before + 3);
}

/// Ответ на ключ ядро помнит не вечно. Позже этого срока повторять нельзя даже тому же клиенту.
#[test]
fn an_edit_in_doubt_is_not_sent_after_the_kernel_forgot_the_key() {
    let mut hub = hub_limits();
    hub.operations.kept_for = Duration::from_secs(1);
    let mut bench = Bench::with(Setting {
        hub,
        ..Setting::default()
    });
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(true));
    let helper = impatient(&bench, &web, &is_due);
    let before = bench.markers();
    let edit = marked(&helper, "2s");
    // Ответа ждут дольше, чем помнят ключ.
    assert!(matches!(edit.send(), Err(Error::TooLate)));
    let unknown = edit.send();
    assert!(
        matches!(unknown, Err(Error::OutcomeUnknown { .. })),
        "{unknown:?}"
    );
    assert_eq!(bench.markers(), before + 1);
}

/// Пока связи не было, владелец правил. Вернувшийся слышит всё по порядку, каждое событие один раз.
#[test]
fn the_news_of_a_broken_hour_are_told_after_the_return() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let id = helper.id();
    helper.subscribe(&[Topic::Document]).unwrap();
    let mut told = Vec::new();
    let mut returns = 0;
    for round in 0..5 {
        bench.owner_marks(f64::from(round) + 0.1);
        bench.door.end_all();
        bench.owner_marks(f64::from(round) + 0.2);
        bench.owner_marks(f64::from(round) + 0.3);
        // Ответ приходит уже по новой связи.
        let revision = helper.situation().unwrap().revision;
        while told.last() != Some(&revision) {
            match helper.next_news(PATIENCE).unwrap().unwrap() {
                News::Event(Event {
                    body: EventBody::Edited { revision, .. },
                    ..
                }) => told.push(revision),
                News::Event(_) => {}
                News::Back(Return::SamePlace) => returns += 1,
                other => panic!("ни разрыва, ни нового места здесь быть не должно: {other:?}"),
            }
        }
    }
    assert_eq!(helper.id(), id);
    assert_eq!(returns, 5);
    let first = told[0].0;
    let expected: Vec<Revision> = (first..first + 15).map(Revision).collect();
    assert_eq!(told, expected);
}

/// Проба жила вместе со связью: ни показать, ни подтвердить её после обрыва нельзя, и в проекте от неё ничего.
#[test]
fn a_gesture_does_not_survive_a_break() {
    let mut bench = Bench::new();
    bench.connector("panel", allow(&TO_EDIT));
    let web = bench.open_web();
    let panel = come_by_web(&web, "panel").unwrap();
    let before = bench.markers();
    let revision = panel.situation().unwrap().revision;
    let marked = Command {
        op: "marker.add".to_owned(),
        input: json!({ "at": "1s" }),
        created_as: None,
    };
    let mut hand = panel.gesture(place(), revision).unwrap();
    hand.show(vec![marked]).unwrap();
    bench.door.end_all();
    panel.situation().unwrap();
    let over = hand.commit().unwrap_err();
    assert_eq!(over.reason(), Some("gesture.over"));
    assert_eq!(bench.markers(), before);
}

/// Дверь закрыли насовсем: библиотека пробует вернуться, сколько велено, и честно сдаётся.
#[test]
fn a_door_closed_for_good_ends_in_an_error() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let hurried = Settings {
        reconnect_for: Duration::from_millis(200),
        ..settings("helper")
    };
    let dial = Web::at(web.address());
    let helper = Client::connect(dial, entrance("helper"), hurried).unwrap();
    drop(web);
    assert!(matches!(helper.situation(), Err(Error::Disconnected)));
    assert!(matches!(
        helper.next_news(PATIENCE),
        Err(Error::Disconnected)
    ));
}

/// Владелец отключил клиента сам: возвращаться незачем, и библиотека не возвращается.
#[test]
fn an_expelled_client_does_not_come_back_by_itself() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let dials = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&dials);
    let dial = through(Web::at(web.address()), move |line| {
        counted.fetch_add(1, Ordering::SeqCst);
        line
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    bench.session.expel(bench.window, helper.id()).unwrap();
    let gone = helper.next_news(PATIENCE).unwrap_err();
    assert_eq!(gone.reason(), Some("connection.closed"));
    assert_eq!(dials.load(Ordering::SeqCst), 1);
}

/// Программа перезапустилась и назвала прежнее место: номер и подписка продолжаются.
#[test]
fn a_restarted_program_returns_to_its_place() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let first = come_by_web(&web, "helper").unwrap();
    let (place, seen) = (first.place(), first.situation().unwrap().event);
    drop(first);
    bench.owner_marks(1.0);
    let again = Settings {
        resume: Some(place.clone()),
        ..settings("helper")
    };
    let second = Client::connect(Web::at(web.address()), entrance("helper"), again).unwrap();
    assert_eq!(second.place(), place);
    second.subscribe_after(&[Topic::Document], seen).unwrap();
    assert!(matches!(next_event(&second).body, EventBody::Edited { .. }));
}

/// Сообщение больше предела до двери не доходит: ошибка называет предел, а связь и другие просьбы целы.
#[test]
fn a_message_over_the_limit_is_refused_before_it_is_sent() {
    struct Counting(Box<dyn Outgoing>, Arc<AtomicUsize>);
    impl Outgoing for Counting {
        fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
            self.0.send(message)?;
            self.1.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn set_largest_message(&mut self, bytes: u64) {
            self.0.set_largest_message(bytes);
        }
    }
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let sent = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&sent);
    let dial = through(Web::at(web.address()), move |line| Line {
        outgoing: Box::new(Counting(line.outgoing, Arc::clone(&counted))),
        ..line
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let revision = helper.situation().unwrap().revision;
    let before = sent.load(Ordering::SeqCst);
    let huge = "x".repeat(2 << 20);
    let refused = helper
        .edit(place(), revision)
        .labelled(&huge)
        .command("marker.add", json!({ "at": "1s" }))
        .send()
        .unwrap_err();
    assert_eq!(refused.reason(), Some("message.too_large"));
    assert_eq!(sent.load(Ordering::SeqCst), before);
    mark(&helper, "1s").unwrap();
}

/// Канал без секрета просят только тем, за кого ручаются: дверь чужому не верит на слово.
#[test]
fn a_client_without_a_secret_is_not_let_in_from_outside() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let dial = Web::at(web.address());
    let refused = Client::connect(dial, Entrance::Vouched, settings("helper"));
    let refused = refused.err().unwrap();
    assert_eq!(refused.reason(), Some("connection.greeting_first"));
}
