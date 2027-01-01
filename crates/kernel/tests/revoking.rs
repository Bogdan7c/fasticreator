//! Право кончается: его забрали, вышел срок, владелец передумал. Ничего из этого нельзя обойти или не заметить.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// Клиент как раз возвращается, когда владелец забирает право. Прежнего права ему не вернёт ни это подключение, ни
/// новое, ни запись, прочитанная раньше.
#[test]
fn a_right_revoked_during_a_connection_stays_revoked() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let session = hub.session().clone();
    let editor = || rights(vec![allow(Right::EditDirectly)]);
    hub.load_rights(&connector("editor"), editor(), at(0))
        .unwrap();
    let link = join_again(&mut hub, "editor", at(0));
    let edit = Need::new(Right::EditDirectly);
    assert!(hub.authorize(link, &edit, at(0)).is_ok());

    let on_its_way = comes_back(arrival("editor", guest("editor")), &session, link.client());
    let read_before = editor();
    hub.set_rights(owner, &connector("editor"), Rights::default(), at(1))
        .unwrap();
    let late = hub.load_rights(&connector("editor"), read_before, at(1));
    let known = reasons::RIGHTS_KNOWN.to_owned();
    assert_eq!(code(late), (RefusalCode::NotAllowedHere, known));

    let back = hub.connect(on_its_way, at(1)).unwrap();
    assert_eq!(back.welcomed, Welcomed::Back);
    let anew = join_again(&mut hub, "editor", at(1));
    let refused = (RefusalCode::Forbidden, reasons::NOT_GRANTED.to_owned());
    for link in [back.link, anew] {
        assert_eq!(code(hub.authorize(link, &edit, at(1))), refused);
        assert_eq!(hub.snapshot(link, at(1)).unwrap().grants, []);
    }
}

/// Права принадлежат коннектору. Забрали у него — забрали у каждого, кто через него подключён.
#[test]
fn everyone_behind_the_connector_loses_the_right() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let export = Need::new(Right::Export);
    let first = join_guest(&mut hub, "maker", vec![allow(Right::Export)], at(0));
    let second = join_again(&mut hub, "maker", at(0));
    let other = join_guest(&mut hub, "other", vec![allow(Right::Export)], at(0));
    let work = || JobOrder::new("export.video", Priority::Background);
    let runs = [first, second, other].map(|link| {
        listen(&mut hub, link, &[Topic::Clients], at(0));
        let job = hub.order_job(link, &export, work(), at(0)).unwrap();
        hub.start_job(job, at(0)).unwrap()
    });
    hub.set_rights(owner, &connector("maker"), Rights::default(), at(1))
        .unwrap();
    let stopped = runs.each_ref().map(JobRun::should_stop);
    assert_eq!(stopped, [true, true, false]);
    for link in [first, second] {
        assert!(hub.authorize(link, &export, at(1)).is_err());
        let told = EventBody::RightsChanged {
            of: link.client(),
            grants: Vec::new(),
        };
        let heard = hear(&mut hub, link, at(1));
        assert!(bodies(&heard).contains(&&told));
    }
    assert!(hub.authorize(other, &export, at(1)).is_ok());
}

/// Владелец передумал: раньше можно было всегда, теперь надо спрашивать. Начатое без спроса обрывается.
#[test]
fn asking_from_now_on_cuts_what_was_allowed_before() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let grants = |decision| {
        let rights = [Right::Export, Right::ReadFrames, Right::EditDirectly];
        rights.map(|right| grant(right, decision)).to_vec()
    };
    let link = join_guest(&mut hub, "maker", grants(Decision::Allow), at(0));
    let begin = |hub: &mut Hub| {
        let work = JobOrder::new("export.video", Priority::Background);
        let job = hub.order_job(link, &Need::new(Right::Export), work, at(1))?;
        let run = hub.start_job(job, at(1))?;
        let frame = picture(10, seconds(5));
        let lease = hub.lend(link, &Need::new(Right::ReadFrames), frame, at(1))?;
        let permit = hub.authorize(link, &Need::new(Right::EditDirectly), at(1))?;
        hub.begin_gesture(GestureId(7), permit.clone(), at(1))?;
        Ok::<_, Refusal>((run, lease.id, permit))
    };
    let (run, lease, permit) = begin(&mut hub).unwrap();
    let ask = rights(grants(Decision::Ask));
    hub.set_rights(owner, &connector("maker"), ask, at(2))
        .unwrap();
    assert!(run.should_stop());
    let cleanup = hub.take_cleanup();
    assert_eq!(cleanup.resources, [lease]);
    assert_eq!(cleanup.gestures, [(link.client(), GestureId(7))]);
    // Разрешение, выданное до перемены, для нового жеста не годится.
    let again = hub.begin_gesture(GestureId(8), permit, at(2));
    let asks = (RefusalCode::Forbidden, reasons::OWNER_ASKED.to_owned());
    assert_eq!(code(again), asks);
}

/// На разрешении «на время» держится поток событий. Время вышло — клиент узнаёт об этом раньше, чем перестаёт
/// видеть правки, иначе он верил бы своей копии.
#[test]
fn the_end_of_a_lasting_answer_is_told() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let asks = vec![grant(Right::ReadProject, Decision::Ask)];
    let link = join_guest(&mut hub, "reader", asks, at(0));
    let need = Need::new(Right::ReadProject).in_variant(VariantId(1));
    let refusal = hub.authorize(link, &need, at(0)).unwrap_err();
    let question = QuestionId(refusal.details["question"].as_u64().unwrap());
    listen(&mut hub, link, &[Topic::Document], at(0));
    hub.answer(owner, question, Answer::For(seconds(10)), at(0))
        .unwrap();
    let wanted = Subscribe {
        topics: vec![Topic::Document, Topic::Frames],
        after: Some(hub.last_event()),
    };
    let answer = EventBody::Answered {
        question,
        to: link.client(),
        decision: Decision::Allow,
        expires_in_ms: Some(10_000),
    };
    let heard = hear(&mut hub, link, at(0));
    assert_eq!(bodies(&heard), [&answer], "срок назван сразу");
    let subscribed = hub.subscribe(link, &wanted, at(0)).unwrap();
    assert_eq!(subscribed.closed, [Topic::Frames], "правки уже открыты");
    hub.publish(from_kernel(edited(1, 1)), at(9));
    assert_eq!(hear(&mut hub, link, at(9)).events.len(), 1);

    // Уборки ещё не было, а правка уже вышла: о конце доступа всё равно сказано прежде неё.
    assert_eq!(hub.next_deadline(), Some(seconds(10)));
    let hidden = hub.publish(from_kernel(edited(1, 2)), at(10));
    let ended = EventBody::AnswerEnded {
        question,
        to: link.client(),
    };
    let heard = hear(&mut hub, link, at(10));
    assert_eq!(bodies(&heard), [&ended]);
    assert!(heard.events[0].number < hidden);
    hub.tick(at(11));
    assert_eq!(hear(&mut hub, link, at(11)).events, [], "и один раз");
}

/// Разрешение «один раз» истратили — конец у него уже был, второго не объявляют. Конец отказа тоже не новость.
#[test]
fn only_a_lost_permission_is_announced() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let asks = vec![grant(Right::Merge, Decision::Ask)];
    let link = join_guest(&mut hub, "asker", asks, at(0));
    listen(&mut hub, link, &[Topic::Clients], at(0));
    let answer = |hub: &mut Hub, variant, answer| {
        let need = Need::new(Right::Merge).in_variant(VariantId(variant));
        let refusal = hub.authorize(link, &need, at(0)).unwrap_err();
        let question = QuestionId(refusal.details["question"].as_u64().unwrap());
        hub.answer(owner, question, answer, at(0)).unwrap();
        (need, question)
    };
    let (used, _) = answer(&mut hub, 1, Answer::Once);
    hub.authorize(link, &used, at(1)).map(drop).unwrap();
    answer(&mut hub, 2, Answer::No);
    let (_, unused) = answer(&mut hub, 3, Answer::Once);
    hear(&mut hub, link, at(1));
    hub.tick(at(100));
    let ended = EventBody::AnswerEnded {
        question: unused,
        to: link.client(),
    };
    assert_eq!(bodies(&hear(&mut hub, link, at(100))), [&ended]);
}

fn clock(running: u64, unix_seconds: u64) -> Now {
    Now {
        running: seconds(running),
        unix_seconds,
    }
}

fn until(unix_seconds: u64) -> Vec<Grant> {
    let mut brief = allow(Right::Export);
    brief.scope.until = Some(unix_seconds);
    vec![brief]
}

/// При запуске часы компьютера спешили на три часа, потом сеть их поправила. Права, выданные и до, и после этого,
/// живут по верному времени.
#[test]
fn a_corrected_clock_does_not_spoil_the_rights() {
    const HOUR: u64 = 3600;
    let mut hub = hub();
    let owner = join_owner(&mut hub, clock(0, START + 3 * HOUR));
    let early = join_guest(
        &mut hub,
        "early",
        until(START + HOUR),
        clock(1, START + 3 * HOUR),
    );
    listen(&mut hub, early, &[Topic::Clients], clock(1, START));
    let export = Need::new(Right::Export);
    let expired = (RefusalCode::Forbidden, reasons::EXPIRED.to_owned());
    hub.tick(clock(2, START + 3 * HOUR));
    let attempt = hub.authorize(early, &export, clock(2, START + 3 * HOUR));
    assert_eq!(code(attempt), expired);
    hear(&mut hub, early, clock(2, START + 3 * HOUR));

    // Часы поправлены.
    hub.tick(clock(3, START));
    assert!(hub.authorize(early, &export, clock(3, START)).is_ok());
    let told = EventBody::RightsChanged {
        of: early.client(),
        grants: until(START + HOUR),
    };
    assert_eq!(bodies(&hear(&mut hub, early, clock(3, START))), [&told]);
    let late = join_guest(&mut hub, "late", until(START + HOUR), clock(60, START + 60));
    assert!(hub.authorize(late, &export, clock(61, START + 61)).is_ok());
    assert_eq!(hub.next_deadline(), Some(seconds(HOUR)));
    // А когда срок действительно вышел, он вышел у обоих.
    hub.tick(clock(HOUR, START + HOUR));
    for link in [early, late] {
        let attempt = hub.authorize(link, &export, clock(HOUR, START + HOUR));
        assert_eq!(code(attempt), expired);
    }

    // Который час, неизвестно: право со сроком не действует, пока часы не вернутся.
    let brief = rights(until(START + 3 * HOUR));
    hub.set_rights(owner, &connector("late"), brief, clock(HOUR, u64::MAX))
        .unwrap();
    let attempt = hub.authorize(late, &export, clock(HOUR + 1, u64::MAX));
    assert_eq!(code(attempt), expired);
    let restored = clock(HOUR + 2, START + HOUR + 2);
    assert!(hub.authorize(late, &export, restored).is_ok());
}

/// Право забрали, пока ресурс для аренды делали, и тут же вернули: прежняя просьба от этого не оживает.
#[test]
fn a_returned_right_does_not_revive_a_lease_being_made() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let frames = || vec![allow(Right::ReadFrames)];
    let link = join_guest(&mut hub, "watcher", frames(), at(0));
    let need = Need::new(Right::ReadFrames);
    let reserved = hub.reserve(link, &need, 10, at(0)).unwrap();
    hub.set_rights(owner, &connector("watcher"), Rights::default(), at(1))
        .unwrap();
    hub.set_rights(owner, &connector("watcher"), rights(frames()), at(2))
        .unwrap();
    let frame = picture(10, seconds(5));
    let refusal = hub.lend_reserved(link, reserved, frame, at(3)).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
}
