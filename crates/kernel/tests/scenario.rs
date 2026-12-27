//! Рабочий день целиком: человек правит в окне, рядом два клиента и наблюдатель.
#![allow(clippy::unwrap_used)]
mod common;

use common::{
    session::{Begun, MAIN, Mirror, Session, Set},
    *,
};
use kernel::*;
use protocol::*;
use std::time::Duration;

fn set(key: &str, object: u64, value: i64, expected: u64) -> Set {
    Set {
        key: key.to_owned(),
        object,
        value,
        expected,
    }
}

fn editor() -> Vec<Grant> {
    vec![
        allow(Right::ReadProject),
        allow(Right::EditDirectly),
        allow(Right::Export),
    ]
}

/// Связь рвётся в тот миг, когда правка подтверждена, а ответ ещё не дошёл. Клиент возвращается и повторяет.
#[test]
fn an_edit_whose_answer_was_lost_is_applied_once() {
    let session = Session::new(hub());
    let (window, painter, builder, watcher) = {
        let mut inside = session.lock();
        let window = join_owner(&mut inside.hub, at(0));
        let painter = join_guest(&mut inside.hub, "painter", editor(), at(0));
        let builder = join_guest(&mut inside.hub, "builder", editor(), at(0));
        let sees = vec![allow(Right::ReadProject), allow(Right::ReadTelemetry)];
        let watcher = join_guest(&mut inside.hub, "watcher", sees, at(0));
        for link in [painter, watcher] {
            listen(&mut inside.hub, link, &EVERY_TOPIC, at(0));
        }
        (window, painter, builder, watcher)
    };
    let (document, snapshot) = session.read(painter, at(0));
    let mut mirror = Mirror::from(document, &snapshot);
    session.edit(window, &set("cut", 1, 10, 0), at(1)).unwrap();
    session
        .edit(builder, &set("title", 2, 20, 0), at(1))
        .unwrap();
    let heard = hear(&mut session.lock().hub, painter, at(1));
    assert!(mirror.follow(&heard));

    // Клиент красит клип, и связь рвётся: правка уже применена, а ответ пропал по дороге.
    let paint = set("paint", 3, 30, 2);
    let lost = session.edit(painter, &paint, at(2)).unwrap();
    session.lock().hub.disconnect(painter, at(2));
    // Пока его нет, человек правит дальше, в том числе тот же клип.
    session.edit(window, &set("trim", 3, 31, 3), at(3)).unwrap();

    let stale = session.edit(painter, &paint, at(4));
    assert_eq!(
        stale.unwrap(),
        Receipt {
            repeated: true,
            ..lost.clone()
        }
    );
    let back = {
        let mut inside = session.lock();
        let arrival = arrival("painter", guest("painter"));
        let id = inside.hub.session().clone();
        let arrival = comes_back(arrival, &id, painter.client());
        let back = inside.hub.connect(arrival, at(5)).unwrap();
        assert_eq!(back.welcomed, Welcomed::Back);
        assert_eq!(back.link.client(), painter.client());
        listen_after(
            &mut inside.hub,
            back.link,
            &EVERY_TOPIC,
            mirror.up_to,
            at(5),
        );
        back.link
    };
    let again = session.edit(back, &paint, at(5)).unwrap();
    assert!(again.repeated);
    assert_eq!(again.revision, lost.revision);

    // Применено один раз, ручная правка цела, а пропущенное досказано без разрыва.
    let inside = session.lock();
    let paints = inside.applied.iter().filter(|(_, key)| key == "paint");
    assert_eq!(paints.count(), 1);
    assert_eq!(inside.document.values[&3], 31);
    drop(inside);
    let heard = hear(&mut session.lock().hub, back, at(5));
    assert_eq!(heard.gap, None);
    assert!(mirror.follow(&heard));
    assert_eq!(mirror.document, session.lock().document);

    // Намеренный конфликт объясним: видно, что лежит сейчас и кто был раньше.
    let refusal = session
        .edit(back, &set("repaint", 3, 32, 3), at(6))
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    assert_eq!(refusal.conflicts[0].current, Some(31.into()));
    assert_eq!(session.lock().document.values[&3], 31);

    // Наблюдатель видел всё и ничего не мог изменить.
    let edits = hear(&mut session.lock().hub, watcher, at(6));
    let edits = bodies(&edits)
        .into_iter()
        .filter(|body| matches!(body, EventBody::Edited { .. }))
        .count();
    assert_eq!(edits, 4);
    let forbidden = session.edit(watcher, &set("sneak", 1, 0, 9), at(6));
    assert_eq!(
        code(forbidden),
        (RefusalCode::Forbidden, reasons::NOT_GRANTED.to_owned())
    );
}

/// Обрыв приходится между подготовкой правки и её публикацией: исход один из двух, но не половина.
#[test]
fn a_break_while_publishing_leaves_a_clear_outcome() {
    let session = Session::new(hub());
    let painter = join_guest(&mut session.lock().hub, "painter", editor(), at(0));
    let paint = set("paint", 1, 5, 0);
    let Begun::Ready(prepared) = session.begin(painter, &paint, at(1)).unwrap() else {
        panic!("такой операции ещё не было");
    };
    session.lock().hub.disconnect(painter, at(1));
    session.publish(*prepared, at(1)).unwrap();
    let mut inside = session.lock();
    let again = arrival("painter", guest("painter"));
    let id = inside.hub.session().clone();
    let back = inside
        .hub
        .connect(comes_back(again, &id, painter.client()), at(2))
        .unwrap();
    drop(inside);
    assert!(session.edit(back.link, &paint, at(2)).unwrap().repeated);
    assert_eq!(session.lock().applied.len(), 1);
}

/// Право отзывают, пока идут поток событий, экспорт, аренда и жест: всё это обрывается сразу.
#[test]
fn revoking_a_right_cuts_everything_that_stood_on_it() {
    let session = Session::new(hub());
    let mut inside = session.lock();
    let hub = &mut inside.hub;
    let window = join_owner(hub, at(0));
    let mut grants = editor();
    grants.push(allow(Right::ReadFrames));
    let builder = join_guest(hub, "builder", grants, at(0));
    listen(hub, builder, &EVERY_TOPIC, at(0));
    hub.publish(from_kernel(edited(1, 1)), at(1));

    let mut order = JobOrder::new("export.video", Priority::Background);
    order.when_client_leaves = WhenClientLeaves::Finish;
    let export = Need::new(Right::Export);
    let job = hub.order_job(builder, &export, order, at(1)).unwrap();
    let run = hub.start_next_job(&["export.video"], at(1)).unwrap();
    let frames = Need::new(Right::ReadFrames).in_variant(MAIN);
    let offer = picture(100, Duration::from_secs(5));
    let lease = hub.lend(builder, &frames, offer, at(1)).unwrap();
    let edit = Need::new(Right::EditDirectly).in_variant(MAIN);
    let permit = hub.authorize(builder, &edit, at(1)).unwrap();
    hub.begin_gesture(GestureId(7), permit, at(1)).unwrap();
    assert!(!run.should_stop());
    assert!(hub.take_cleanup().is_empty());

    // Владелец оставил только чтение проекта в другом варианте.
    let mut left = allow(Right::ReadProject);
    left.scope.variants = vec![VariantId(2)];
    let client = builder.client();
    hub.set_rights(
        window,
        &connector("builder"),
        rights(vec![left.clone()]),
        at(2),
    )
    .unwrap();

    assert!(run.should_stop(), "исполнитель видит это без замка");
    let cleanup = hub.take_cleanup();
    assert_eq!(cleanup.resources, [lease.id]);
    assert_eq!(cleanup.gestures, [(client, GestureId(7))]);
    assert_eq!(
        code(hub.lease(builder, lease.id, at(2))),
        (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned())
    );
    // Правка, лежавшая в очереди до отзыва, клиенту уже не показана.
    let heard = hear(hub, builder, at(2));
    let heard = bodies(&heard);
    assert!(
        !heard
            .iter()
            .any(|body| matches!(body, EventBody::Edited { .. }))
    );
    let told = EventBody::RightsChanged {
        of: client,
        grants: vec![left],
    };
    assert!(heard.contains(&&told));

    // Готовый файл, сданный после отзыва, не принимается, а причина названа.
    let result = Outcome::Done(Some("/films/secret.mp4".into()));
    let settled = hub.finish_job(run, result, &InputVersions::new(), at(3));
    assert_eq!(settled, Settled::Stopped);
    let JobState::Failed { refusal } = hub.job(window, job, at(3)).unwrap().state else {
        panic!("работа сорвана отзывом права");
    };
    assert_eq!(refusal.missing_right, Some(Right::Export));
    assert_eq!(
        code(hub.authorize(builder, &export, at(3))).0,
        RefusalCode::Forbidden
    );
}

/// Наблюдатель не успевает читать. Остальные его не ждут, а он узнаёт, что именно перечитать.
#[test]
fn a_slow_watcher_recovers_from_a_snapshot() {
    let mut few = limits();
    few.events.waiting = std::num::NonZeroUsize::new(4).unwrap();
    let session = Session::new(hub_with(few));
    let (window, slow, quick) = {
        let mut inside = session.lock();
        let hub = &mut inside.hub;
        let window = join_owner(hub, at(0));
        let sees = || vec![allow(Right::ReadProject)];
        let slow = join_guest(hub, "slow", sees(), at(0));
        let quick = join_guest(hub, "quick", sees(), at(0));
        for link in [slow, quick] {
            listen(hub, link, &[Topic::Document], at(0));
        }
        (window, slow, quick)
    };
    let start = |link| {
        let (document, snapshot) = session.read(link, at(0));
        Mirror::from(document, &snapshot)
    };
    let (mut slow_copy, mut quick_copy) = (start(slow), start(quick));
    for step in 0..20 {
        let edit = set(&format!("step-{step}"), step % 3, step as i64, step);
        session.edit(window, &edit, at(1)).unwrap();
        let heard = hear(&mut session.lock().hub, quick, at(1));
        assert!(quick_copy.follow(&heard), "быстрый ничего не теряет");
    }
    assert_eq!(quick_copy.document, session.lock().document);

    let heard = hear(&mut session.lock().hub, slow, at(2));
    let gap = heard.gap.clone().unwrap();
    assert_eq!(gap.topics, [Topic::Document]);
    assert_eq!(
        gap.lost.unwrap() + heard.events.len() as u64,
        20,
        "сосчитано каждое"
    );
    assert!(!slow_copy.follow(&heard));
    let (document, snapshot) = session.read(slow, at(2));
    let mut slow_copy = Mirror::from(document, &snapshot);
    session.edit(window, &set("last", 9, 9, 20), at(3)).unwrap();
    assert!(slow_copy.follow(&hear(&mut session.lock().hub, slow, at(3))));
    assert_eq!(slow_copy.document, session.lock().document);
}
