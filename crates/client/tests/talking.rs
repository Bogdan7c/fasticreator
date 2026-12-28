//! Один и тот же разговор по каждому из каналов: внутри программы, строками по трубам, через сокет и через WebSocket.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{Client, Error, News, protocol::*};
use common::*;
use serde_json::json;

/// Чужая программа работает рядом с владельцем: узнала, что можно, прочитала, поправила, услышала об этом и о его правке,
/// отменила своё. Его работа при этом цела.
fn works_beside_the_owner(bench: &Bench, helper: &Client) {
    let before = bench.markers();
    let known = helper.capabilities().unwrap();
    assert!(known.list.iter().any(|own| own.id == "marker.add"));
    assert!(known.reasons.contains_key("right.not_granted"));

    let clips = helper.pages("clip.list", json!({}), place());
    let clips: Vec<Value> = clips
        .map(|page| page.unwrap().items)
        .flat_map(|items| items.as_array().unwrap().clone())
        .collect();
    assert!(!clips.is_empty());

    let now = helper.situation().unwrap();
    let heard = helper
        .subscribe_after(&[Topic::Document], now.event)
        .unwrap();
    assert_eq!(heard.closed, []);
    let edit = helper
        .edit(place(), now.revision)
        .command("marker.add", json!({ "at": "1.5s" }))
        .labelled("Mark the beat");
    // Примерка рассказывает то же, а проекта не меняет.
    let tried = edit.try_on().unwrap();
    assert_eq!(tried.mode, EditMode::DryRun);
    assert_eq!(bench.markers(), before);
    let done = edit.send().unwrap();
    assert_eq!(done.touched.len(), tried.touched.len());
    assert_eq!(bench.markers(), before + 1);
    // Послали тот же пакет ещё раз — второй метки нет.
    assert!(edit.send().unwrap().repeated);
    assert_eq!(bench.markers(), before + 1);

    let own = next_event(helper);
    let EventBody::Edited {
        revision, label, ..
    } = &own.body
    else {
        panic!("ждали своей правки: {own:?}");
    };
    assert_eq!((*revision, &**label), (done.revision, "Mark the beat"));
    assert_eq!(own.client, Some(helper.id()));
    // Файла у проекта ещё не было, и первая же правка с ним разошлась.
    assert!(matches!(next_event(helper).body, EventBody::Unsaved { .. }));
    bench.owner_marks(3.0);
    let others = next_event(helper);
    assert!(
        matches!(others.body, EventBody::Edited { .. }),
        "{others:?}"
    );
    assert_ne!(others.client, own.client);

    let revision = helper.situation().unwrap().revision;
    helper.undo(VariantId(1), revision).unwrap();
    assert_eq!(bench.markers(), before + 1, "метка владельца на месте");
    let undone = next_event(helper);
    assert!(
        matches!(undone.body, EventBody::Undone { .. }),
        "{undone:?}"
    );
    assert!(is_quiet(helper));

    // Больше отменять нечего: чужого не трогают.
    let revision = helper.situation().unwrap().revision;
    let nothing = helper.undo(VariantId(1), revision).unwrap_err();
    assert_eq!(nothing.reason(), Some("history.nothing_left"));
    assert_eq!(bench.markers(), before + 1);
}

/// Право только смотреть — это право только смотреть, каким бы каналом ни пришли.
fn may_not_edit(bench: &Bench, watcher: &Client) {
    let before = bench.markers();
    let refused = mark(watcher, "2s").unwrap_err();
    let refusal = refused.refusal().unwrap();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert_eq!(refusal.missing_right, Some(Right::EditDirectly));
    assert_eq!(bench.markers(), before);
}

fn at_the_table() -> Bench {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    bench.connector("watcher", allow(&TO_EDIT[..2]));
    bench
}

#[test]
fn inside_the_program() {
    let bench = at_the_table();
    works_beside_the_owner(&bench, &come_inside(&bench, "helper").unwrap());
    may_not_edit(&bench, &come_inside(&bench, "watcher").unwrap());
}

#[test]
fn over_two_pipes() {
    let bench = at_the_table();
    works_beside_the_owner(&bench, &come_by_streams(&bench, "helper").unwrap());
    may_not_edit(&bench, &come_by_streams(&bench, "watcher").unwrap());
}

#[cfg(unix)]
#[test]
fn through_the_local_socket() {
    let bench = at_the_table();
    let local = bench.open_local();
    works_beside_the_owner(&bench, &come_locally(&local, "helper").unwrap());
    may_not_edit(&bench, &come_locally(&local, "watcher").unwrap());
}

#[test]
fn through_the_web_socket() {
    let bench = at_the_table();
    let web = bench.open_web();
    works_beside_the_owner(&bench, &come_by_web(&web, "helper").unwrap());
    may_not_edit(&bench, &come_by_web(&web, "watcher").unwrap());
}

/// Клиенты не мешают друг другу и отменяют каждый своё.
#[test]
fn several_programs_edit_at_once() {
    let mut bench = Bench::new();
    let names = ["ann", "bob", "cat", "dan"];
    for name in names {
        bench.connector(name, allow(&TO_EDIT));
    }
    let web = bench.open_web();
    let before = bench.markers();
    std::thread::scope(|scope| {
        for (number, name) in names.into_iter().enumerate() {
            let web = &web;
            scope.spawn(move || {
                let client = come_by_web(web, name).unwrap();
                for step in 0..5 {
                    mark(&client, &format!("{}s", 10 + number * 10 + step)).unwrap();
                }
                let revision = client.situation().unwrap().revision;
                client.undo(VariantId(1), revision).unwrap();
            });
        }
    });
    assert_eq!(bench.markers(), before + 16);
}

#[test]
fn a_gesture_becomes_one_step_and_a_forgotten_one_leaves_nothing() {
    let mut bench = Bench::new();
    bench.connector("panel", allow(&TO_EDIT));
    let web = bench.open_web();
    let panel = come_by_web(&web, "panel").unwrap();
    let before = bench.markers();
    let marked = |at: &str| Command {
        op: "marker.add".to_owned(),
        input: json!({ "at": at }),
        created_as: None,
    };
    let revision = panel.situation().unwrap().revision;
    let mut hand = panel.gesture(place(), revision).unwrap();
    hand.show(vec![marked("1.1s")]).unwrap();
    hand.show(vec![marked("1.2s")]).unwrap();
    assert_eq!(bench.markers(), before, "проба видна только хозяину");
    let done = hand.commit().unwrap();
    assert_eq!(done.gesture, Some(hand.id()));
    assert_eq!(bench.markers(), before + 1);

    let mut forgotten = panel.gesture(place(), done.revision).unwrap();
    forgotten.show(vec![marked("1.3s")]).unwrap();
    drop(forgotten);
    let now = panel.situation().unwrap();
    assert_eq!(now.gesture, None);
    assert_eq!(bench.markers(), before + 1);
    let cancelled = panel.gesture(place(), now.revision).unwrap();
    cancelled.cancel().unwrap();
    assert!(panel.situation().unwrap().gesture.is_none());
}

/// Программа, которая новостей не читает, узнаёт, что она их потеряла, и с какого места продолжать.
#[test]
fn unread_news_end_with_a_gap() {
    let mut bench = Bench::new();
    bench.connector("sleepy", allow(&TO_EDIT));
    let web = bench.open_web();
    let few = client::Settings {
        news_waiting: 3,
        ..settings("sleepy")
    };
    let dial = client::Web::at(web.address());
    let sleepy = Client::connect(dial, entrance("sleepy"), few).unwrap();
    sleepy.subscribe(&[Topic::Document]).unwrap();
    for second in 0..12 {
        bench.owner_marks(f64::from(second) + 0.5);
    }
    let mut last = EventNumber(0);
    let mut lost = 0;
    let latest = sleepy.situation().unwrap().event;
    while last < latest {
        match sleepy.next_news(PATIENCE).unwrap() {
            Some(News::Gap(gap)) => {
                assert_eq!(gap.topics, [Topic::Document]);
                lost += gap.lost.unwrap();
                last = gap.resume_after;
            }
            Some(News::Event(event)) => {
                assert!(event.number > last);
                last = event.number;
            }
            other => panic!("ждали новости: {other:?}"),
        }
    }
    assert!(lost > 0);
}

#[test]
fn a_closed_client_says_so() {
    let mut bench = Bench::new();
    bench.connector("ann", allow(&TO_EDIT));
    let web = bench.open_web();
    let ann = come_by_web(&web, "ann").unwrap();
    let copy = ann.clone();
    ann.close();
    assert!(matches!(copy.situation(), Err(Error::Closed)));
    assert!(matches!(copy.next_news(PATIENCE), Err(Error::Closed)));
    bench.wait("дверь пуста", || {
        bench.door.connections().is_empty()
    });
}
