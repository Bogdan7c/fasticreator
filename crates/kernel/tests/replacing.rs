//! Открыли другой проект: клиенты остались, а всё, что держалось на прежнем, кончилось.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

fn next_film() -> ProjectId {
    ProjectId::new("next film").unwrap()
}

fn worker(hub: &mut Hub) -> Link {
    let grants = [Right::ReadProject, Right::EditDirectly, Right::ReadFrames].map(allow);
    join_guest(hub, "worker", grants.to_vec(), at(0))
}

/// Подписчик узнаёт о другом проекте разрывом, и прежних новостей в его очереди больше нет.
#[test]
fn a_subscriber_learns_the_name_of_the_new_project() {
    let mut hub = hub();
    let link = worker(&mut hub);
    let topics = [Topic::Document, Topic::Playback];
    listen(&mut hub, link, &topics, at(0));
    hub.publish(from_kernel(edited(1, 1)), at(0));
    hub.publish(from_kernel(playback(5)), at(0));
    let number = hub.replace_project(&next_film(), at(1));
    let heard = hear(&mut hub, link, at(1));
    let gap = heard.gap.unwrap();
    assert_eq!(gap.project, Some(next_film()));
    assert_eq!(gap.topics, topics);
    assert_eq!(gap.resume_after, number);
    assert!(heard.events.is_empty(), "{:?}", heard.events);
    assert!(hub.snapshot(link, at(1)).unwrap().playback.is_empty());

    // Дальше всё идёт как обычно, и второй раз о том же не говорят.
    hub.publish(from_kernel(edited(1, 2)), at(2));
    let heard = hear(&mut hub, link, at(2));
    assert_eq!((heard.gap, heard.events.len()), (None, 1));
}

/// Клиент дочитал всё до перемены и отключился. Вернувшись с последним своим номером, он всё равно узнаёт, что проект уже
/// другой.
#[test]
fn a_client_that_missed_the_change_is_told() {
    let mut hub = hub();
    let link = worker(&mut hub);
    hub.publish(from_kernel(edited(1, 1)), at(0));
    let last = hub.last_event();
    let number = hub.replace_project(&next_film(), at(1));
    for after in [EventNumber(0), last] {
        listen_after(&mut hub, link, &[Topic::Document], after, at(1));
        let gap = hear(&mut hub, link, at(1)).gap.unwrap();
        assert_eq!(gap.project, Some(next_film()), "{after:?}");
    }
    listen_after(&mut hub, link, &[Topic::Document], number, at(1));
    assert_eq!(hear(&mut hub, link, at(1)).gap, None);
}

/// Очередь переполнилась уже после перемены, а имя нового проекта клиент ещё не прочитал: оно не пропадает.
#[test]
fn an_overflow_does_not_hide_the_new_project() {
    let mut few = limits();
    few.events.waiting = std::num::NonZeroUsize::new(2).unwrap();
    let mut hub = hub_with(few);
    let link = worker(&mut hub);
    listen(&mut hub, link, &[Topic::Document], at(0));
    hub.replace_project(&next_film(), at(1));
    for revision in 1..6 {
        hub.publish(from_kernel(edited(1, revision)), at(1));
    }
    let gap = hear(&mut hub, link, at(1)).gap.unwrap();
    assert_eq!(gap.project, Some(next_film()));
    assert_eq!(gap.lost, None, "сколько пропало до перемены, неизвестно");
}

/// Жесты и аренды прежнего проекта возвращены по одному разу, а работы и права остались.
#[test]
fn what_stood_on_the_former_project_is_over() {
    let mut hub = hub();
    let link = worker(&mut hub);
    let main = VariantId(1);
    let frames = Need::new(Right::ReadFrames).in_variant(main);
    let offer = picture(10, Duration::from_secs(5));
    let lease = hub.lend(link, &frames, offer, at(0)).unwrap();
    let edit = Need::new(Right::EditDirectly).in_variant(main);
    let permit = hub.authorize(link, &edit, at(0)).unwrap();
    hub.begin_gesture(GestureId(3), permit, at(0)).unwrap();
    let order = JobOrder::new("export.video", Priority::Background);
    let job = hub.order_job(link, &edit, order, at(0)).unwrap();

    hub.replace_project(&next_film(), at(1));
    let cleanup = hub.take_cleanup();
    assert_eq!(cleanup.resources, [lease.id]);
    assert_eq!(cleanup.gestures, [(link.client(), GestureId(3))]);
    assert!(hub.take_cleanup().is_empty());
    assert!(hub.end_gesture(link, GestureId(3)).is_err());
    assert_eq!(
        code(hub.lease(link, lease.id, at(1))).1,
        reasons::LEASE_OVER.to_owned()
    );
    assert!(hub.job(link, job, at(1)).is_ok(), "работа доделывается");
    assert!(hub.authorize(link, &edit, at(1)).is_ok());
}
