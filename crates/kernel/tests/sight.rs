//! Кому что видно: события, снимок и работы глазами клиентов с разными правами.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::*;
use kernel::*;
use protocol::*;

const WORK: &str = "media.probe";

fn in_variant(right: Right, variant: u64) -> Grant {
    let mut grant = allow(right);
    grant.scope.variants = vec![VariantId(variant)];
    grant.scope.project = Some(project());
    grant
}

/// Работа ядра, которая кончилась так. `variant` — для какого варианта считали.
fn finished(hub: &mut Hub, variant: Option<u64>, outcome: Outcome) -> JobId {
    let mut order = JobOrder::new(WORK, Priority::Interactive);
    order.input = variant.map(|variant| JobInput {
        variant: VariantId(variant),
        revision: Revision(1),
    });
    let job = hub.order_own_job(order, at(0)).unwrap();
    let run = hub.start_next_job(&[WORK], at(0)).unwrap();
    let _ = hub.finish_job(run, outcome, &InputVersions::new(), at(0));
    job
}

fn file(path: &str) -> Outcome {
    Outcome::Done(Some(path.into()))
}

/// Состояние работы, как его видно в ответе, в снимке и в событии. Все три пути обязаны совпасть.
fn seen(hub: &mut Hub, link: Link, job: JobId) -> Option<JobState> {
    let answer = hub.job(link, job, at(0)).ok().map(|job| job.state);
    let snapshot = hub.snapshot(link, at(0)).unwrap().jobs;
    let in_snapshot = snapshot.into_iter().find(|seen| seen.id == job);
    assert_eq!(in_snapshot.map(|job| job.state), answer);
    listen_after(hub, link, &[Topic::Jobs], EventNumber(0), at(0));
    let heard = hear(hub, link, at(0));
    assert_eq!(heard.gap, None);
    let told = bodies(&heard)
        .into_iter()
        .rev()
        .find_map(|body| match body {
            EventBody::Job { job: told } if told.id == job => Some(told.state.clone()),
            _ => None,
        });
    assert_eq!(told, answer);
    answer
}

/// Право на содержимое одного варианта не открывает содержимого работы, о которой неизвестно, чья она.
#[test]
fn content_of_an_unnamed_place_needs_an_unlimited_right() {
    let mut hub = hub();
    let branch = vec![
        in_variant(Right::ReadProject, 2),
        in_variant(Right::ReadContent, 2),
    ];
    let branch = join_guest(&mut hub, "branch", branch, at(0));
    let everywhere = vec![allow(Right::ReadProject), allow(Right::ReadContent)];
    let everywhere = join_guest(&mut hub, "everywhere", everywhere, at(0));

    let private = finished(&mut hub, None, file("/private/wedding.mp4"));
    let bare = JobState::Done { result: None };
    let path = |path: &str| JobState::Done {
        result: Some(path.into()),
    };
    assert_eq!(seen(&mut hub, branch, private), Some(bare));
    let full = path("/private/wedding.mp4");
    assert_eq!(seen(&mut hub, everywhere, private), Some(full));

    let own = finished(&mut hub, Some(2), file("/films/draft.mp4"));
    let full = path("/films/draft.mp4");
    assert_eq!(seen(&mut hub, branch, own), Some(full));
    let foreign = finished(&mut hub, Some(1), file("/films/final.mp4"));
    assert_eq!(seen(&mut hub, branch, foreign), None, "вариант закрыт");
}

/// Код срыва виден, а путь к файлу внутри него — содержимое.
#[test]
fn details_of_a_failure_are_content() {
    let mut hub = hub();
    let viewer = join_guest(&mut hub, "viewer", vec![allow(Right::ReadProject)], at(0));
    let owner = join_owner(&mut hub, at(0));
    let failure = Refusal::new(RefusalCode::Failed)
        .because("file.unreadable")
        .in_field("path")
        .with("path", "/private/wedding.mp4");
    let job = finished(&mut hub, Some(1), Outcome::Failed(failure.clone()));
    let bare = Refusal::new(RefusalCode::Failed).because("file.unreadable");
    let failed = |refusal| Some(JobState::Failed { refusal });
    assert_eq!(seen(&mut hub, viewer, job), failed(bare));
    assert_eq!(seen(&mut hub, owner, job), failed(failure));
}

/// Каждое событие о документе, показе и кадрах видно только там, где клиенту открыт этот вариант.
#[test]
fn every_kind_of_news_stays_in_its_variant() {
    let mut hub = hub();
    let branch = vec![
        in_variant(Right::ReadProject, 2),
        in_variant(Right::ReadTelemetry, 2),
    ];
    let branch = join_guest(&mut hub, "branch", branch, at(0));
    let stranger = join_guest(&mut hub, "stranger", Vec::new(), at(0));
    for link in [branch, stranger] {
        listen(&mut hub, link, &EVERY_TOPIC, at(0));
    }
    let about = |variant| {
        let id = VariantId(variant);
        [
            edited(variant, 1),
            EventBody::Undone {
                variant: id,
                revision: Revision(2),
                undone: operation("cut"),
                touched: Vec::new(),
            },
            EventBody::Saved {
                variant: id,
                revision: Revision(2),
                project: ProjectId::new("film").unwrap(),
            },
            EventBody::Playback {
                variant: id,
                state: "paused".into(),
            },
            EventBody::WindowChanged {
                variant: id,
                version: 1,
                changed: Vec::new(),
                at: "0s".to_owned(),
                is_playing: false,
            },
            frame(variant),
        ]
    };
    for body in about(1).into_iter().chain(about(2)) {
        hub.publish(from_kernel(body), at(0));
    }
    // Замеры ни к какому варианту не относятся: ограниченного права на них мало.
    let reading = "queue".into();
    hub.publish(from_kernel(EventBody::Diagnostic { reading }), at(0));

    let heard = hear(&mut hub, branch, at(0));
    let mut expected = about(2);
    let EventBody::Edited { label, .. } = &mut expected[0] else {
        panic!("это правка");
    };
    label.clear();
    assert_eq!(bodies(&heard), expected.each_ref());
    assert_eq!(hear(&mut hub, stranger, at(0)).events, []);

    // Показ, который видно в событиях, видно и в снимке.
    let playback = |hub: &mut Hub, link| {
        let snapshot = hub.snapshot(link, at(0)).unwrap();
        snapshot.playback.into_keys().collect::<Vec<_>>()
    };
    assert_eq!(playback(&mut hub, branch), [VariantId(2)]);
    assert_eq!(playback(&mut hub, stranger), []);
    let owner = join_owner(&mut hub, at(0));
    assert_eq!(playback(&mut hub, owner), [VariantId(1), VariantId(2)]);
}

/// Глубокая запись требует ещё одного права, и место у него проверяется так же: в чужом варианте и там, где вариант
/// не назван, ограниченного мало.
#[test]
fn an_extra_right_is_checked_in_the_same_place() {
    let mut hub = hub();
    let grants = vec![allow(Right::ReadTelemetry), in_variant(Right::ReadDeep, 2)];
    let link = join_guest(&mut hub, "engineer", grants, at(0));
    listen(&mut hub, link, &EVERY_TOPIC, at(0));
    let reading = "passes".into();
    let passes = EventBody::Diagnostic { reading };
    for body in [passes, frame(1), frame(2)] {
        let deep = from_kernel(body).needing(Right::ReadDeep);
        hub.publish(deep, at(0));
    }
    assert_eq!(bodies(&hear(&mut hub, link, at(0))), [&frame(2)]);
}

/// В вопросе лежит путь к файлу, поэтому чужого вопроса гость не видит ни в снимке, ни в событиях.
#[test]
fn a_question_is_between_the_client_and_the_owner() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let asks = || vec![grant(Right::Merge, Decision::Ask)];
    let first = join_guest(&mut hub, "first", asks(), at(0));
    let second = join_guest(&mut hub, "second", asks(), at(0));
    for link in [owner, first, second] {
        listen(&mut hub, link, &[Topic::Clients], at(0));
    }
    let need = Need::new(Right::Merge);
    hub.authorize(first, &need, at(0)).unwrap_err();
    let asked = |hub: &mut Hub, link| {
        let questions = hub.snapshot(link, at(0)).unwrap().questions;
        let heard = hear(hub, link, at(0));
        let told = bodies(&heard)
            .into_iter()
            .filter(|body| matches!(body, EventBody::Asked { .. }));
        assert_eq!(told.count(), questions.len());
        questions.len()
    };
    assert_eq!(asked(&mut hub, owner), 1);
    assert_eq!(asked(&mut hub, first), 1);
    assert_eq!(asked(&mut hub, second), 0);
}

/// Отказ, который вынесла сама сессия, виден там же, где и отказы ядра.
#[test]
fn a_refusal_of_the_session_reaches_the_client_and_the_owner() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "cutter", Vec::new(), at(0));
    let other = join_guest(&mut hub, "other", Vec::new(), at(0));
    for link in [owner, link, other] {
        listen(&mut hub, link, &[Topic::Clients], at(0));
    }
    let refusal = Refusal::new(RefusalCode::NotAllowedHere).because("track.locked");
    let cause = Cause::operation(link.client(), operation("cut"));
    for _ in 0..3 {
        hub.publish_refusal(cause.clone(), &refusal, at(0));
    }
    let told = EventBody::Refused {
        refusal: refusal.clone().into(),
    };
    for link in [owner, link] {
        let heard = hear(&mut hub, link, at(0));
        assert_eq!(bodies(&heard), [&told]);
        assert_eq!(heard.events[0].operation, Some(operation("cut")));
    }
    assert_eq!(hear(&mut hub, other, at(0)).events, []);
    let noted = hub.snapshot(link, at(0)).unwrap().refusals;
    assert_eq!(
        (noted[0].refusal.clone(), noted[0].times),
        (refusal.into(), 3)
    );
}

/// Дождались ответов служб. Об этом узнаёт тот, кто ждал, на какие бы темы он ни подписался, и больше никто.
#[test]
fn only_the_one_who_waited_hears_that_answers_are_ready() {
    let mut hub = hub();
    let grants = || vec![allow(Right::ReadProject)];
    let waited = join_guest(&mut hub, "one", grants(), at(0));
    let other = join_guest(&mut hub, "two", grants(), at(0));
    listen(&mut hub, waited, &[Topic::Frames], at(0));
    listen(&mut hub, other, &EVERY_TOPIC, at(0));
    let ready = EventBody::AnswersReady {
        to: waited.client(),
        waited: operation("pin"),
    };
    hub.publish(from_kernel(ready.clone()), at(0));
    assert_eq!(bodies(&hear(&mut hub, waited, at(0))), [&ready]);
    assert!(hear(&mut hub, other, at(0)).events.is_empty());
}
