//! Аренды: срок, пределы и возвращение ровно один раз.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn viewer(hub: &mut Hub, name: &str) -> Link {
    join_guest(hub, name, vec![allow(Right::ReadFrames)], at(0))
}

fn take(hub: &mut Hub, link: Link, bytes: u64, seconds: u64, now: Now) -> Result<Lease, Refusal> {
    let need = Need::new(Right::ReadFrames);
    let offer = picture(bytes, Duration::from_secs(seconds));
    hub.lend(link, &need, offer, now)
}

/// Медленный наблюдатель взял кадр и пропал. Кадр возвращается в срок, без его участия.
#[test]
fn a_slow_client_does_not_keep_a_frame_past_its_time() {
    let mut hub = hub();
    let link = viewer(&mut hub, "slow");
    let short = take(&mut hub, link, 10, 2, at(0)).unwrap();
    let long = take(&mut hub, link, 10, 1000, at(0)).unwrap();
    assert_eq!(short.expires_in_ms, 2000);
    assert_eq!(long.expires_in_ms, 5000, "общий предел сильнее просьбы");
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(2)));
    assert_eq!(
        hub.lease(link, short.id, at(1)).unwrap().expires_in_ms,
        1000
    );
    // Срок действует и до уборки.
    let over = (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned());
    assert_eq!(code(hub.lease(link, short.id, at(2))), over);
    hub.tick(at(2));
    assert_eq!(hub.take_cleanup().resources, [short.id]);
    hub.tick(at(5));
    assert_eq!(hub.take_cleanup().resources, [long.id]);
    hub.tick(at(6));
    assert!(hub.take_cleanup().is_empty());
}

/// Тот, кто делал, пропал вместе с занятым местом. Место, байты и согласие «один раз» возвращаются сами.
#[test]
fn an_abandoned_place_returns_by_itself() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(
        &mut hub,
        "client",
        vec![grant(Right::ReadFrames, Decision::Ask)],
        at(0),
    );
    let need = Need::new(Right::ReadFrames);
    let most = hub.limits().leases.bytes_per_client;
    hub.reserve(link, &need, most, at(0)).unwrap_err();
    let question = hub.questions(owner, at(0)).unwrap().remove(0).id;
    hub.answer(owner, question, Answer::Once, at(0)).unwrap();
    // Согласие одно, а место бросают дважды.
    drop(hub.reserve(link, &need, most, at(0)).unwrap());
    drop(hub.reserve(link, &need, most, at(1)).unwrap());
    let kept = hub.reserve(link, &need, most, at(1)).unwrap();
    let busy = hub.reserve(link, &need, 1, at(1)).unwrap_err();
    assert_eq!(busy.code, RefusalCode::Busy, "живое место занято");
    hub.give_up(kept, at(1));
}

/// Клиент закрыл связь, а присланное им ещё исполняют. Кадров ему больше не делают, начатый велят бросить, а сам он на месте.
#[test]
fn nothing_is_made_for_those_who_cannot_hear() {
    let mut hub = hub();
    let link = viewer(&mut hub, "gone");
    let need = Need::new(Right::ReadFrames);
    let lease = take(&mut hub, link, 10, 3, at(0)).unwrap();
    let begun = hub.reserve(link, &need, 10, at(0)).unwrap();
    hub.stop_delivering(link, at(1));
    assert!(begun.stop().load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(hub.take_cleanup().resources, [lease.id]);
    let refused = hub.reserve(link, &need, 10, at(1)).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some(reasons::LEASE_DELIVERY));
    assert!(hub.standing(link).is_ok());
}

#[test]
fn a_resource_comes_back_exactly_once() {
    let mut hub = hub();
    let link = viewer(&mut hub, "careful");
    let other = viewer(&mut hub, "other");
    let lease = take(&mut hub, link, 10, 3, at(0)).unwrap();
    // Чужую аренду не вернуть и не узнать, есть ли она.
    let over = (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned());
    assert_eq!(code(hub.release(other, lease.id, at(1))), over);
    assert_eq!(code(hub.lease(other, lease.id, at(1))), over);
    hub.release(link, lease.id, at(1)).unwrap();
    assert_eq!(code(hub.release(link, lease.id, at(1))), over);
    hub.tick(at(10));
    hub.disconnect(link, at(10));
    assert_eq!(hub.take_cleanup().resources, [lease.id]);

    let forgotten = take(&mut hub, other, 10, 3, at(10)).unwrap();
    hub.disconnect(other, at(11));
    hub.disconnect(other, at(11));
    hub.tick(at(20));
    assert_eq!(hub.take_cleanup().resources, [forgotten.id]);
    assert_eq!(hub.take_cleanup(), Cleanup::default());
}

/// Место освобождается, когда память действительно вернули, а не когда клиент сказал «спасибо».
#[test]
fn the_limit_counts_what_is_really_taken() {
    let mut few = limits();
    few.leases.per_client = 2;
    few.leases.bytes_per_client = 100;
    let mut hub = hub_with(few);
    let link = viewer(&mut hub, "greedy");
    let first = take(&mut hub, link, 10, 5, at(0)).unwrap();
    let too_large = (RefusalCode::Busy, reasons::LEASE_TOO_LARGE.to_owned());
    assert_eq!(code(take(&mut hub, link, 91, 5, at(0))), too_large);
    take(&mut hub, link, 90, 5, at(0)).unwrap();
    let too_many = (RefusalCode::Busy, reasons::LEASE_TOO_MANY.to_owned());
    assert_eq!(code(take(&mut hub, link, 0, 5, at(0))), too_many);
    let other = viewer(&mut hub, "other");
    assert!(
        take(&mut hub, other, 100, 5, at(0)).is_ok(),
        "чужой предел не трогает"
    );

    hub.release(link, first.id, at(1)).unwrap();
    assert_eq!(code(take(&mut hub, link, 0, 5, at(1))), too_many);
    assert_eq!(hub.take_cleanup().resources, [first.id]);
    assert!(take(&mut hub, link, 0, 5, at(1)).is_ok());
}

/// Отказ «занято» не тратит разрешение, которое владелец дал один раз.
#[test]
fn a_busy_answer_does_not_spend_the_owners_yes() {
    let mut few = limits();
    few.leases.per_client = 1;
    let mut hub = hub_with(few);
    let owner = join_owner(&mut hub, at(0));
    let grants = vec![
        allow(Right::ReadFrames),
        grant(Right::ReadDeep, Decision::Ask),
    ];
    let link = join_guest(&mut hub, "engineer", grants, at(0));
    let deep = Need::new(Right::ReadDeep);
    let lend = |hub: &mut Hub| hub.lend(link, &deep, picture(1, Duration::from_secs(5)), at(0));
    let refusal = lend(&mut hub).unwrap_err();
    let question = QuestionId(refusal.details["question"].as_u64().unwrap());
    let frame = take(&mut hub, link, 1, 5, at(0)).unwrap();
    hub.answer(owner, question, Answer::Once, at(0)).unwrap();
    assert_eq!(code(lend(&mut hub)).0, RefusalCode::Busy);
    hub.release(link, frame.id, at(0)).unwrap();
    assert_eq!(hub.take_cleanup().resources, [frame.id]);
    assert!(lend(&mut hub).is_ok());
}

#[test]
fn one_client_moves_only_so_many_things_at_once() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = vec![allow(Right::EditDirectly)];
    let link = join_guest(&mut hub, "mover", grants, at(0));
    let edit = Need::new(Right::EditDirectly);
    let mut begin = |link, gesture| {
        let permit = hub.authorize(link, &edit, at(0)).unwrap();
        hub.begin_gesture(GestureId(gesture), permit, at(0))
    };
    begin(link, 1).unwrap();
    // Номера жестов придумывает клиент, поэтому у разных клиентов они совпадают.
    begin(owner, 1).unwrap();
    assert_eq!(code(begin(link, 1)).1, reasons::GESTURE_EXISTS);
    begin(link, 2).unwrap();
    assert_eq!(code(begin(link, 3)).1, reasons::TOO_MANY_GESTURES);
    let permit = hub.end_gesture(link, GestureId(1)).unwrap();
    assert_eq!(permit.client(), link.client());
    assert_eq!(hub.confirm(&permit, at(0)), Ok(()));
    let twice = code(hub.end_gesture(link, GestureId(1)));
    assert_eq!(twice.0, RefusalCode::NotFound);
    hub.disconnect(link, at(1));
    let gestures = hub.take_cleanup().gestures;
    assert_eq!(gestures, [(link.client(), GestureId(2))]);
}
