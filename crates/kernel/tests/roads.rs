//! Матрица «право × дорога»: отняли право — кончается всё, что по нему шло, и то, что просят заново, и то, что начато раньше.
//! Какое действие каким правом закрыто, проверяют матрицы по реестру; здесь проверяют сами проверки на каждой дороге.
//!
//! Каждую дорогу проходят дважды: с полными правами она обязана быть открыта, иначе отказ после отзыва ничего не доказывает.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, capability, clips, everything, film, mark, package, settings};
use common::program::PROBE;
use common::*;
use kernel::*;
use protocol::*;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const CLIENT: &str = "maker";
const EXPORT: &str = "test.export";
const LEDGER: &str = "test.ledger";

/// Действие, которое заводит работу; с `engineering` во входе ему нужно ещё одно право.
struct Toll;

impl Actions for Toll {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            rights_by_input: vec![Right::Engineering],
            ..capability(EXPORT, CapabilityKind::Job, vec![Right::Export])
        }]
    }

    fn access(&self, _: &str, input: &Value) -> Result<Vec<operations::Access>, Refusal> {
        let is_engineering = input["engineering"] == true;
        Ok(is_engineering
            .then(|| Right::Engineering.into())
            .into_iter()
            .collect())
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        let order = JobOrder::new(PROBE, Priority::Interactive);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

/// Чтение службы, закрытое своим правом: так читают журнал и прочее, чего нет в документе.
struct Ledger;

impl Readings for Ledger {
    fn list(&self) -> Vec<Capability> {
        vec![capability(
            LEDGER,
            CapabilityKind::Query,
            vec![Right::ReadDeep],
        )]
    }

    fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: json!([]),
            next: None,
        })
    }
}

/// Отдаёт четыре байта на время.
struct Bytes4;

impl Resources for Bytes4 {
    fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        Ok(Prepared::new(4, |_| {
            Ok(Supply {
                offer: picture(4, Duration::from_secs(60)),
                resource: Arc::new(LentBytes(vec![1, 2, 3, 4].into())),
            })
        }))
    }
}

/// Чем дорога оказалась закрыта.
#[derive(Debug, PartialEq)]
enum Barred {
    /// Отказ называет недостающее право.
    Lacks(Right),
    /// Отказ названной причиной: отдавать уже нечего.
    Told(String),
    /// Подписка есть, а темы в ней нет.
    Closed,
    /// Ничего не пришло.
    Silent,
}

fn barred(refusal: Refusal) -> Barred {
    match refusal.missing_right {
        Some(right) => Barred::Lacks(right),
        None => Barred::Told(refusal.reason.unwrap_or_default().into()),
    }
}

fn passed<Done>(answer: Result<Done, Refusal>) -> Result<(), Barred> {
    answer.map(drop).map_err(barred)
}

/// Проходит дорогу дважды: `before` — пока у клиента есть всё, `after` — когда `missing` уже отняли (или не отнимали вовсе).
fn walk<Held>(
    missing: &[Right],
    expected: Barred,
    before: impl Fn(&Desk, &Client) -> Held,
    after: impl Fn(&Desk, &Client, Held) -> Result<(), Barred>,
) {
    for is_taken_away in [false, true] {
        let desk = Desk::on(film(), settings(), |own| Ports {
            actions: Arc::new(Toll),
            readings: Arc::new(Ledger),
            resources: Arc::new(Bytes4),
            ..own
        });
        let client = desk.join(CLIENT, everything());
        let held = before(&desk, &client);
        if is_taken_away {
            let left = everything().into_iter();
            let left = left.filter(|grant| !missing.contains(&grant.right));
            let left = rights(desk.host.signed(left.collect()));
            desk.host.set_rights(&connector(CLIENT), left);
        }
        let outcome = after(&desk, &client, held);
        if is_taken_away {
            assert_eq!(outcome, Err(expected), "без {missing:?}");
            return;
        }
        assert_eq!(outcome, Ok(()), "дорога закрыта и с правом {missing:?}");
    }
}

fn nothing(_: &Desk, _: &Client) {}

/// Оба права на правку: без одного из них клиент правит по другому.
const EDITING: [Right; 2] = [Right::EditDirectly, Right::EditOwnVariant];

#[test]
fn an_action_stops_at_its_right() {
    walk(
        &[Right::Export],
        Barred::Lacks(Right::Export),
        nothing,
        |_, client, ()| passed(client.act("one", EXPORT, json!({}))),
    );
}

#[test]
fn a_right_named_by_the_input_is_demanded() {
    walk(
        &[Right::Engineering],
        Barred::Lacks(Right::Engineering),
        nothing,
        |_, client, ()| passed(client.act("one", EXPORT, json!({ "engineering": true }))),
    );
}

#[test]
fn a_reading_stops_at_its_right() {
    walk(
        &[Right::ReadDeep],
        Barred::Lacks(Right::ReadDeep),
        nothing,
        |_, client, ()| passed(client.read(LEDGER, json!({}))),
    );
    walk(
        &[Right::ReadProject],
        Barred::Lacks(Right::ReadProject),
        |desk, _| clips(&desk.document())[0].clone(),
        |_, client, clip| passed(client.read("object.get", json!({ "object": clip }))),
    );
}

#[test]
fn an_edit_and_its_history_stop_at_the_right_to_edit() {
    let lacks = || Barred::Lacks(Right::EditDirectly);
    walk(&EDITING, lacks(), nothing, |_, client, ()| {
        passed(client.send("one", vec![mark(1.0)]))
    });
    walk(
        &EDITING,
        lacks(),
        |_, client| client.send("one", vec![mark(1.0)]).unwrap().revision,
        |_, client, revision| passed(client.undo("back", revision)),
    );
    walk(
        &EDITING,
        lacks(),
        |_, client| {
            let made = client.send("one", vec![mark(1.0)]).unwrap().revision;
            client.undo("back", made).unwrap().revision
        },
        |_, client, revision| passed(client.redo("forth", revision)),
    );
}

#[test]
fn a_gesture_stops_at_the_right_to_edit() {
    walk(
        &EDITING,
        Barred::Lacks(Right::EditDirectly),
        nothing,
        |_, client, ()| passed(client.begin(1)),
    );
    // Начатый до отзыва жест брошен вместе с правом.
    walk(
        &EDITING,
        Barred::Told(reasons::GESTURE_OVER.to_owned()),
        |_, client| drop(client.begin(1).unwrap()),
        |_, client, ()| passed(client.show(1, 1, vec![mark(1.0)])),
    );
}

#[test]
fn what_was_lent_ends_with_the_right() {
    let ask = |client: &Client| {
        client.ask(Request::Acquire {
            resource: "bytes".to_owned(),
            input: json!({}),
            place: Place::root(common::desk::MAIN),
        })
    };
    let taken = |answer| match answer {
        ServerMessage::Lease { lease, .. } => Ok(lease.id),
        ServerMessage::Refused { refusal, .. } => Err(barred(refusal)),
        other => panic!("ждали аренды: {other:?}"),
    };
    walk(
        &[Right::ReadFrames],
        Barred::Lacks(Right::ReadFrames),
        nothing,
        move |_, client, ()| taken(ask(client)).map(drop),
    );
    // Взятое до отзыва больше не читается.
    walk(
        &[Right::ReadFrames],
        Barred::Told(reasons::LEASE_OVER.to_owned()),
        move |_, client| taken(ask(client)).unwrap(),
        |_, client, resource| match client.ask(Request::Fetch {
            resource,
            offset: 0,
        }) {
            ServerMessage::Piece { .. } => Ok(()),
            ServerMessage::Refused { refusal, .. } => Err(barred(refusal)),
            other => panic!("ждали куска: {other:?}"),
        },
    );
}

#[test]
fn work_ordered_before_the_right_was_taken_stops() {
    walk(
        &[Right::Export],
        Barred::Lacks(Right::Export),
        |_, client| {
            let ordered = client.act("one", EXPORT, json!({})).unwrap();
            JobId(ordered["job"].as_u64().unwrap())
        },
        |desk, client, job| match desk.session.job(client.link, job).unwrap().state {
            JobState::Failed { refusal } => Err(barred(refusal)),
            JobState::Queued { .. } => Ok(()),
            other => panic!("работа в неожиданном состоянии: {other:?}"),
        },
    );
}

#[test]
fn a_subscription_hears_nothing_without_the_right() {
    let topics = [
        (Topic::Document, Right::ReadProject),
        (Topic::Jobs, Right::ReadProject),
        (Topic::Playback, Right::ReadProject),
        (Topic::Frames, Right::ReadTelemetry),
        (Topic::Diagnostics, Right::ReadTelemetry),
        (Topic::Settings, Right::ReadSettings),
        (Topic::Shelves, Right::ReadContent),
    ];
    for (topic, right) in topics {
        walk(&[right], Barred::Closed, nothing, |_, client, ()| {
            let wanted = Subscribe {
                topics: vec![topic],
                after: None,
            };
            match client.ask(Request::Subscribe(wanted)) {
                ServerMessage::Subscribed { closed, .. } if closed.is_empty() => Ok(()),
                ServerMessage::Subscribed { .. } => Err(Barred::Closed),
                other => panic!("ждали подписки: {other:?}"),
            }
        });
    }
    // Подписка, открытая до отзыва, после него молчит о чужих правках.
    walk(
        &[Right::ReadProject],
        Barred::Silent,
        |_, client| {
            client.listen(&[Topic::Document]);
            drop(client.news());
        },
        |desk, client, ()| {
            desk.owner().send("owners", vec![mark(1.0)]).unwrap();
            let news = client.news();
            let is_told = news
                .iter()
                .any(|body| matches!(body, EventBody::Edited { .. }));
            if is_told { Ok(()) } else { Err(Barred::Silent) }
        },
    );
}

#[test]
fn a_variant_of_the_project_stops_at_its_rights() {
    walk(
        &EDITING,
        Barred::Lacks(Right::EditOwnVariant),
        nothing,
        |_, client, ()| passed(client.make("one", "Draft")),
    );
    let drafted = |_: &Desk, client: &Client| {
        let made = client.make("one", "Draft").unwrap().id;
        let cut = package("cut", client.revision_of(made), vec![mark(1.0)]);
        let place = Place::root(made);
        client.edit(Edit { place, ..cut }).unwrap();
        made
    };
    walk(
        &[Right::ReadProject],
        Barred::Lacks(Right::ReadProject),
        drafted,
        |_, client, made| passed(client.read_in(made, "variant.compare", Value::Null)),
    );
    walk(
        &[Right::Merge],
        Barred::Lacks(Right::Merge),
        drafted,
        |_, client, made| passed(client.accept("take", &common::branch::everything_of(made))),
    );
}

/// Идущую работу отзыв обрывает: исполнителю велено остановиться, а принесённое им не принимают.
#[test]
fn running_work_stops_with_the_right() {
    walk(
        &[Right::Export],
        Barred::Lacks(Right::Export),
        |desk, client| {
            let ordered = client.act("one", EXPORT, json!({})).unwrap();
            let run = desk.host.start_next_job(&[PROBE]).unwrap();
            (JobId(ordered["job"].as_u64().unwrap()), run)
        },
        |desk, client, (job, run)| {
            let is_told_to_stop = run.stop_flag().is_raised();
            let done = Outcome::Done(None);
            let _ = desk.host.finish_job(run, done, &InputVersions::new());
            match desk.session.job(client.link, job).unwrap().state {
                JobState::Failed { refusal } => {
                    assert!(is_told_to_stop, "исполнителю не велели остановиться");
                    Err(barred(refusal))
                }
                JobState::Done { .. } => Ok(()),
                other => panic!("работа в неожиданном состоянии: {other:?}"),
            }
        },
    );
}

fn situation(client: &Client) -> Situation {
    match client.ask(Request::Situation) {
        ServerMessage::Situation { situation, .. } => *situation,
        other => panic!("ждали положения дел: {other:?}"),
    }
}

/// Снимок положения дел показывает ровно то, что вышло: отнятого нет ни в списке прав, ни среди чужих работ.
#[test]
fn the_situation_shows_only_what_is_left() {
    for right in Right::ALL.iter().copied() {
        walk(&[right], Barred::Silent, nothing, |_, client, ()| {
            let listed = situation(client).grants;
            let is_listed = listed.iter().any(|own| own.right == right);
            is_listed.then_some(()).ok_or(Barred::Silent)
        });
    }
    // Работу, заказанную владельцем, видит только тот, кому виден проект.
    walk(
        &[Right::ReadProject],
        Barred::Silent,
        |desk, _| drop(desk.owner().act("owners", EXPORT, json!({})).unwrap()),
        |_, client, ()| {
            let is_shown = !situation(client).jobs.is_empty();
            is_shown.then_some(()).ok_or(Barred::Silent)
        },
    );
}

fn subscribed_and_behind(_: &Desk, client: &Client) {
    client.listen(&[Topic::Document]);
    drop(client.news());
}

fn hears_edits(client: &Client) -> Result<(), Barred> {
    let news = client.news();
    let is_told = news
        .iter()
        .any(|body| matches!(body, EventBody::Edited { .. }));
    is_told.then_some(()).ok_or(Barred::Silent)
}

/// Непрочитанное подписки отзыв забирает вместе с правом, а выданное заново право прежнюю подписку не оживляет.
#[test]
fn unread_news_leave_with_the_right() {
    walk(
        &[Right::ReadProject],
        Barred::Silent,
        |desk, client| {
            subscribed_and_behind(desk, client);
            desk.owner().send("owners", vec![mark(1.0)]).unwrap();
        },
        |_, client, ()| hears_edits(client),
    );
    let desk = Desk::on(film(), settings(), |own| own);
    let client = desk.join(CLIENT, everything());
    subscribed_and_behind(&desk, &client);
    let owner = desk.owner();
    owner.send("owners", vec![mark(1.0)]).unwrap();
    for grants in [Vec::new(), everything()] {
        let given = rights(desk.host.signed(grants));
        desk.host.set_rights(&connector(CLIENT), given);
    }
    owner.send("more", vec![mark(2.0)]).unwrap();
    assert_eq!(hears_edits(&client), Err(Barred::Silent));
    // Новая подписка слышит как обычно.
    client.listen(&[Topic::Document]);
    owner.send("last", vec![mark(3.0)]).unwrap();
    assert_eq!(hears_edits(&client), Ok(()));
}
