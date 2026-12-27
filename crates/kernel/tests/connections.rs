//! Кто может войти, кем он станет и что остаётся после обрыва.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn painter() -> Arrival {
    arrival("painter", guest("painter"))
}

/// Права художника, записанные владельцем заранее.
fn let_painter_read(hub: &mut Hub) {
    let reads = rights(vec![allow(Right::ReadProject)]);
    hub.load_rights(&connector("painter"), reads, at(0))
        .unwrap();
}

#[test]
fn strangers_stay_outside_until_the_owner_opens_the_door() {
    let mut closed = limits();
    closed.clients.guests = 0;
    let mut hub = hub_with(closed);
    assert_eq!(
        code(hub.connect(painter(), at(0))),
        (RefusalCode::Forbidden, reasons::GUESTS_CLOSED.to_owned())
    );
    join_owner(&mut hub, at(0));

    let mut open = limits();
    open.clients.guests = 1;
    hub.set_limits(open);
    let first = hub.connect(painter(), at(0)).unwrap();
    let second = arrival("second", guest("second"));
    assert_eq!(
        code(hub.connect(second.clone(), at(0))),
        (RefusalCode::Busy, reasons::TOO_MANY_CLIENTS.to_owned())
    );
    // Место занимает подключённый, а не тот, кого ещё ждут обратно.
    hub.disconnect(first.link, at(0));
    hub.connect(second, at(0)).unwrap();
}

#[test]
fn both_sides_agree_on_the_language_and_the_ways_to_pass_a_frame() {
    let mut hub = hub();
    let mut foreign = painter();
    foreign.greeting.version = Version {
        major: VERSION.major + 1,
        minor: 0,
    };
    let refusal = hub.connect(foreign, at(0)).err().unwrap();
    assert_eq!(refusal.code, RefusalCode::Incompatible);
    let ours = format!("{}.{}", VERSION.major, VERSION.minor);
    assert_eq!(refusal.details["speaks"], ours);

    let mut web = painter();
    web.greeting.deliveries = vec![Delivery::Encoded, Delivery::Raw];
    web.deliveries = vec![Delivery::Raw, Delivery::Shared];
    let connected = hub.connect(web, at(0)).unwrap();
    assert_eq!(connected.version, VERSION);
    assert_eq!(connected.deliveries, [Delivery::Raw]);
    // Общего пути нет — кадр не отдают, хотя ядро его умеет.
    let mut shared = picture(10, Duration::from_secs(1));
    shared.delivery = Delivery::Shared;
    let need = Need::new(Right::ReadFrames);
    assert_eq!(
        code(hub.lend(connected.link, &need, shared, at(0))),
        (RefusalCode::Unavailable, reasons::LEASE_DELIVERY.to_owned())
    );
}

/// Номер клиента не секрет, поэтому чужое место по нему не получить.
#[test]
fn nobody_takes_another_clients_place() {
    let mut hub = hub();
    let session = hub.session().clone();
    let link = hub.connect(painter(), at(0)).unwrap().link;
    let thief = arrival("painter", guest("thief"));
    let thief = hub
        .connect(comes_back(thief, &session, link.client()), at(1))
        .unwrap();
    assert_eq!(thief.welcomed, Welcomed::Anew);
    assert_ne!(thief.link.client(), link.client());
    assert!(hub.snapshot(link, at(1)).is_ok(), "хозяин места не задет");

    // Номер из другого запуска ядра здесь тоже ничего не значит.
    hub.disconnect(link, at(2));
    let other_run = SessionId::new("run-0").unwrap();
    let lost = hub
        .connect(comes_back(painter(), &other_run, link.client()), at(2))
        .unwrap();
    assert_eq!(lost.welcomed, Welcomed::Anew);
}

/// Проект закрыли и открыли другой, а у чужого клиента осталось подключение к прежнему ядру.
#[test]
fn a_link_from_a_closed_session_opens_nothing() {
    let mut former = hub();
    let_painter_read(&mut former);
    let guest = former.connect(painter(), at(0)).unwrap().link;
    let read = Need::new(Right::ReadProject);
    let permit = former.authorize(guest, &read, at(0)).unwrap();
    let mut hub = hub();
    join_owner(&mut hub, at(0));
    let closed = (
        RefusalCode::Forbidden,
        reasons::CONNECTION_CLOSED.to_owned(),
    );
    assert_eq!(code(hub.snapshot(guest, at(0))), closed);
    assert_eq!(code(hub.confirm(&permit, at(0))), closed);
    let everything = Rights::everything();
    let attempt = hub.set_rights(guest, &connector("painter"), everything, at(0));
    assert_eq!(code(attempt), closed);
}

/// Старая связь ещё считается живой, а клиент уже пришёл по новой.
#[test]
fn a_new_connection_replaces_the_dead_one() {
    let mut hub = hub();
    let session = hub.session().clone();
    let mut old = hub.connect(painter(), at(0)).unwrap();
    let new = hub
        .connect(comes_back(painter(), &session, old.link.client()), at(1))
        .unwrap();
    assert_eq!(new.welcomed, Welcomed::Back);
    assert_eq!(new.link.client(), old.link.client());
    assert!(old.ear.has_news(), "прежний слушатель разбужен");
    assert_eq!(
        code(hub.snapshot(old.link, at(1))),
        (
            RefusalCode::Forbidden,
            reasons::CONNECTION_CLOSED.to_owned()
        )
    );
    // Прежний адаптер заметил обрыв последним. Нового подключения это не касается.
    hub.disconnect(old.link, at(2));
    assert!(hub.snapshot(new.link, at(2)).is_ok());
}

#[test]
fn a_client_returns_with_the_rights_it_has_now() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let session = hub.session().clone();
    let export = Need::new(Right::Export);
    let link = join_guest(&mut hub, "painter", vec![allow(Right::Export)], at(0));
    let mut order = JobOrder::new("export.video", Priority::Background);
    order.when_client_leaves = WhenClientLeaves::Finish;
    hub.order_job(link, &export, order, at(0)).unwrap();
    let run = hub.start_next_job(&["export.video"], at(0)).unwrap();
    hub.disconnect(link, at(1));
    assert!(!run.should_stop(), "экспорт велено доделать без клиента");

    // Пока его не было, владелец забрал право в настройках.
    let left = rights(vec![allow(Right::ReadProject)]);
    hub.set_rights(owner, &connector("painter"), left, at(2))
        .unwrap();
    assert!(run.should_stop(), "экспорт держался на этом праве");
    let back = hub
        .connect(comes_back(painter(), &session, link.client()), at(2))
        .unwrap();
    assert_eq!(back.welcomed, Welcomed::Back);
    assert_eq!(
        code(hub.authorize(back.link, &export, at(2))).0,
        RefusalCode::Forbidden
    );
    // Старая запись о правах не возвращает прежних: последней идёт нынешняя.
    listen_after(
        &mut hub,
        back.link,
        &[Topic::Clients],
        EventNumber(0),
        at(2),
    );
    let heard = hear(&mut hub, back.link, at(2));
    let last = bodies(&heard)
        .into_iter()
        .rfind(|body| matches!(body, EventBody::RightsChanged { .. }));
    let now = EventBody::RightsChanged {
        of: link.client(),
        grants: vec![allow(Right::ReadProject)],
    };
    assert_eq!(last, Some(&now));
}

/// Ушедших помнят ограниченно, но того, чьи работы доделываются, не забывают раньше их конца.
#[test]
fn the_gone_are_forgotten_in_time() {
    let mut few = limits();
    few.clients.remembered = 1;
    let mut hub = hub_with(few);
    let session = hub.session().clone();
    let busy = join_guest(&mut hub, "busy", vec![allow(Right::Export)], at(0));
    let mut order = JobOrder::new("export.video", Priority::Background);
    order.when_client_leaves = WhenClientLeaves::Finish;
    let need = Need::new(Right::Export);
    hub.order_job(busy, &need, order, at(0)).unwrap();
    let run = hub.start_next_job(&["export.video"], at(0)).unwrap();
    hub.disconnect(busy, at(0));
    let idle = [(); 2].map(|()| join_again(&mut hub, "idle", at(1)));
    for link in idle {
        hub.disconnect(link, at(2));
    }
    let returns = |hub: &mut Hub, name: &str, link: Link, now| {
        let arrival = arrival(name, guest(name));
        let connected = hub.connect(comes_back(arrival, &session, link.client()), now);
        connected.unwrap()
    };
    assert_eq!(
        returns(&mut hub, "idle", idle[0], at(3)).welcomed,
        Welcomed::Anew
    );
    assert_eq!(
        returns(&mut hub, "idle", idle[1], at(3)).welcomed,
        Welcomed::Back
    );

    // Экспорт шёл дольше, чем помнят ушедших. Срок считается с его конца: заказчик успеет за итогом.
    hub.tick(at(500));
    let id = run.id();
    let result = Outcome::Done(None);
    let settled = hub.finish_job(run, result.clone(), &InputVersions::new(), at(500));
    assert_eq!(settled, Settled::Accepted);
    hub.tick(at(559));
    let back = returns(&mut hub, "busy", busy, at(559));
    assert_eq!(back.welcomed, Welcomed::Back);
    let done = JobState::Done { result: None };
    assert_eq!(hub.job(back.link, id, at(559)).unwrap().state, done);
    hub.disconnect(back.link, at(559));
    assert_eq!(hub.next_deadline(), Some(Duration::from_secs(619)));
    hub.tick(at(619));
    let late = returns(&mut hub, "busy", busy, at(619));
    assert_eq!(late.welcomed, Welcomed::Anew);
}

/// Чужой коннектор сколько угодно раз подключается и уходит: места того, кто потерял связь, он не займёт.
#[test]
fn strangers_do_not_push_out_someone_who_lost_the_connection() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let session = hub.session().clone();
    let link = hub.connect(painter(), at(0)).unwrap().link;
    hub.disconnect(link, at(1));
    for _ in 0..50 {
        let restless = join_again(&mut hub, "restless", at(1));
        hub.disconnect(restless, at(1));
    }
    let back = hub
        .connect(comes_back(painter(), &session, link.client()), at(2))
        .unwrap();
    assert_eq!(back.welcomed, Welcomed::Back);
    // И память о нём самом ограничена: владелец, художник и четверо последних.
    let seen = hub.snapshot(owner, at(2)).unwrap().participants.len();
    assert_eq!(seen, 2 + hub.limits().clients.remembered);
}

#[test]
fn the_owner_shows_a_client_the_door() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "painter", vec![allow(Right::Export)], at(0));
    let other = join_guest(&mut hub, "other", Vec::new(), at(0));
    let mut order = JobOrder::new("export.video", Priority::Background);
    order.when_client_leaves = WhenClientLeaves::Finish;
    let need = Need::new(Right::Export);
    let queued = hub.order_job(link, &need, order.clone(), at(0)).unwrap();
    let run = hub.start_next_job(&["export.video"], at(0)).unwrap();
    assert_eq!(run.id(), queued);
    let waiting = hub.order_job(link, &need, order, at(0)).unwrap();

    assert_eq!(
        code(hub.expel(other, link.client(), at(1))),
        (RefusalCode::Forbidden, reasons::OWNER_ONLY.to_owned())
    );
    hub.expel(owner, link.client(), at(1)).unwrap();
    assert!(run.should_stop());
    let state = |hub: &mut Hub, job| hub.job(owner, job, at(1)).unwrap().state;
    assert_eq!(state(&mut hub, waiting), JobState::Cancelled);
    assert_eq!(state(&mut hub, queued), JobState::Stopping);
    let session = hub.session().clone();
    let again = hub
        .connect(comes_back(painter(), &session, link.client()), at(2))
        .unwrap();
    assert_eq!(again.welcomed, Welcomed::Anew, "прежнего места больше нет");
}

/// Владелец видит, кто подключён и в чём кому отказано; остальные видят только себя.
#[test]
fn the_owner_sees_everyone() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    listen(&mut hub, owner, &[Topic::Clients], at(0));
    let_painter_read(&mut hub);
    let painter = hub.connect(painter(), at(0)).unwrap().link;
    listen(&mut hub, painter, &[Topic::Clients], at(0));
    let other = join_guest(&mut hub, "other", Vec::new(), at(0));
    for _ in 0..50 {
        let secret = Need::new(Right::Microphone);
        hub.authorize(painter, &secret, at(1)).unwrap_err();
    }
    hub.disconnect(other, at(2));

    let snapshot = hub.snapshot(owner, at(2)).unwrap();
    let seen: Vec<(&str, bool)> = snapshot
        .participants
        .iter()
        .map(|one| (one.name.as_str(), one.is_here))
        .collect();
    assert_eq!(
        seen,
        [("Window", true), ("painter", true), ("other", false)]
    );
    let refusals = &snapshot.participants[1].refusals;
    assert_eq!((refusals.len(), refusals[0].times), (1, 50));
    assert_eq!(hub.snapshot(painter, at(2)).unwrap().participants, []);

    let refused = |batch: &Batch| {
        let refused = bodies(batch)
            .into_iter()
            .filter(|body| matches!(body, EventBody::Refused { .. }));
        refused.count()
    };
    let heard = hear(&mut hub, owner, at(2));
    assert_eq!(refused(&heard), 1, "настойчивость не засыпает владельца");
    let joined = bodies(&heard)
        .into_iter()
        .filter(|body| matches!(body, EventBody::ClientJoined { .. }));
    assert_eq!(joined.count(), 2);
    let heard = hear(&mut hub, painter, at(2));
    assert_eq!(bodies(&heard).len(), 1, "о других клиентах ему не говорят");
    assert_eq!(refused(&heard), 1);
}
