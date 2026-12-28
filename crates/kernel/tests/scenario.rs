//! Рабочий день целиком: человек правит в окне, рядом два клиента и наблюдатель.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    allow, code,
    desk::{Desk, clips, fade, film, moment, package, settings, turn},
    mirror::Mirror,
    program::{Frames, ORDER, Orders, PROBE, frame, order},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::Arc;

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
    let desk = Desk::new();
    let window = desk.owner();
    let painter = desk.join("painter", editor());
    let builder = desk.join("builder", editor());
    let sees = vec![allow(Right::ReadProject), allow(Right::ReadTelemetry)];
    let watcher = desk.join("watcher", sees);
    for client in [&painter, &watcher] {
        client.listen(&common::EVERY_TOPIC);
    }
    let clips = clips(&desk.document());
    let start = desk.revision();
    let mut mirror = Mirror::read(&painter);
    window.send("cut", vec![turn(&clips[0], 10.0)]).unwrap();
    builder.send("title", vec![turn(&clips[1], 20.0)]).unwrap();
    mirror.follow(&painter, &painter.hear()).unwrap();

    // Клиент красит клип, и связь рвётся: правка уже применена, а ответ пропал по дороге.
    let paint = package("paint", desk.revision(), vec![fade(&clips[2], 30.0)]);
    let lost = painter.edit(paint.clone()).unwrap();
    desk.session.disconnect(painter.link);
    // Пока его нет, человек правит дальше, в том числе тот же клип.
    window.send("trim", vec![fade(&clips[2], 31.0)]).unwrap();
    // Прежнее подключение уже закрыто. Ответ на сделанное оно всё равно узнаёт, а нового не сделает.
    let stale = painter.edit(paint.clone()).unwrap();
    assert_eq!(
        stale,
        Receipt {
            repeated: true,
            ..lost.clone()
        }
    );
    let back = painter.returns("painter");
    back.listen_after(&common::EVERY_TOPIC, Some(mirror.up_to));
    let again = back.edit(paint).unwrap();
    assert!(again.repeated);
    assert_eq!(again.revision, lost.revision);

    // Применено один раз, ручная правка цела, а пропущенное досказано без разрыва.
    assert_eq!(desk.revision(), Revision(start.0 + 4));
    assert_eq!(back.opacity(&clips[2]), 31.0);
    let heard = back.hear();
    assert_eq!(heard.gap, None);
    mirror.follow(&back, &heard).unwrap();
    assert_eq!(mirror.objects, Mirror::read(&back).objects);

    // Намеренный конфликт объясним: видно, что лежит сейчас и кто был раньше.
    let repaint = package("repaint", lost.revision, vec![fade(&clips[2], 32.0)]);
    let refusal = back.edit(repaint).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Conflict);
    let dispute = &refusal.conflicts[0];
    assert_eq!(dispute.current, Some(json!({ "look.opacity": 31.0 })));
    let changed = dispute.changed.clone().unwrap();
    assert_eq!(changed.by, Some(window.id()));
    assert_eq!(back.opacity(&clips[2]), 31.0);

    // Наблюдатель видел всё и ничего не мог изменить.
    let edits = watcher.news();
    let edits = edits
        .iter()
        .filter(|body| matches!(body, EventBody::Edited { .. }));
    assert_eq!(edits.count(), 4);
    let forbidden = watcher.send("sneak", vec![fade(&clips[0], 1.0)]);
    assert_eq!(
        code(forbidden),
        (RefusalCode::Forbidden, reasons::NOT_GRANTED.to_owned())
    );
}

/// Обрыв приходится между подготовкой правки и её публикацией: исход один из двух, но не половина.
#[test]
fn a_break_while_publishing_leaves_a_clear_outcome() {
    let desk = Desk::new();
    let painter = desk.join("painter", editor());
    let clips = clips(&desk.document());
    let start = desk.revision();
    let paint = package("paint", start, vec![fade(&clips[0], 5.0)]);
    let first = std::thread::scope(|threads| {
        let (clock, client, paint) = (desk.clock.clone(), painter.clone(), paint.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.edit(paint)
        });
        let stopped = desk.clock.wait_until_stopped();
        desk.session.disconnect(painter.link);
        drop(stopped);
        running.join().unwrap()
    });
    let back = painter.returns("painter");
    let again = back.edit(paint).unwrap();
    assert!(again.repeated);
    assert_eq!(first.unwrap().revision, again.revision);
    assert_eq!(desk.revision(), Revision(start.0 + 1));
}

/// Право отзывают, пока идут поток событий, экспорт, аренда и жест: всё это обрывается сразу.
#[test]
fn revoking_a_right_cuts_everything_that_stood_on_it() {
    let frames = Frames::default();
    let resources = Arc::new(frames.clone());
    let desk = Desk::on(film(), settings(), |ports| Ports {
        actions: Arc::new(Orders),
        resources,
        ..ports
    });
    let window = desk.owner();
    let clips = clips(&desk.document());
    let mut grants = editor();
    grants.push(allow(Right::ReadFrames));
    let builder = desk.join("builder", grants);
    builder.listen(&common::EVERY_TOPIC);
    window.send("cut", vec![turn(&clips[0], 10.0)]).unwrap();

    let export = order(Priority::Background, &[]);
    let answer = builder.act("export", ORDER, export.clone()).unwrap();
    let job: JobId = serde_json::from_value(answer["job"].clone()).unwrap();
    let run = desk.host.start_next_job(&[PROBE]).unwrap();
    let lease = match builder.ask(frame(100, moment(5))) {
        ServerMessage::Lease { lease, .. } => lease,
        other => panic!("{other:?}"),
    };
    builder.begin(7).unwrap();
    builder.show(7, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    assert!(!run.should_stop());
    assert_eq!(frames.held(), 1);

    // Владелец оставил только чтение проекта в другом варианте.
    let mut left = allow(Right::ReadProject);
    left.scope.variants = vec![VariantId(2)];
    let left = desk.host.signed(vec![left]);
    let rights = common::rights(left.clone());
    desk.session
        .set_rights(desk.window, &common::connector("builder"), rights)
        .unwrap();

    assert!(run.should_stop(), "исполнитель видит это без замка");
    assert_eq!(frames.held(), 0);
    assert_eq!(
        code(desk.session.resource(builder.link, lease.id)),
        (RefusalCode::NotFound, reasons::LEASE_OVER.to_owned())
    );
    assert_eq!(
        code(builder.commit(7, 1, "commit")).1,
        reasons::GESTURE_OVER
    );
    // Правка, лежавшая в очереди до отзыва, клиенту уже не показана.
    let heard = builder.news();
    let is_edit = |body: &EventBody| matches!(body, EventBody::Edited { .. });
    assert!(!heard.iter().any(is_edit));
    let told = EventBody::RightsChanged {
        of: builder.id(),
        grants: left,
    };
    assert!(heard.contains(&told));

    // Готовый файл, сданный после отзыва, не принимается, а причина названа.
    let result = Outcome::Done(Some("/films/secret.mp4".into()));
    let settled = desk.host.finish_job(run, result, &InputVersions::new());
    assert_eq!(settled, Settled::Stopped);
    let JobState::Failed { refusal } = desk.session.job(desk.window, job).unwrap().state else {
        panic!("работа сорвана отзывом права");
    };
    assert_eq!(refusal.missing_right, Some(Right::Export));
    assert_eq!(
        code(builder.act("again", ORDER, export)).0,
        RefusalCode::Forbidden
    );
}

/// Наблюдатель не успевает читать. Остальные его не ждут, а он узнаёт, что именно перечитать.
#[test]
fn a_slow_watcher_recovers_from_a_snapshot() {
    let mut few = settings();
    few.hub.events.waiting = std::num::NonZeroUsize::new(4).unwrap();
    let desk = Desk::with(film(), few, Arc::new(NothingHere));
    let window = desk.owner();
    let clips = clips(&desk.document());
    let sees = || vec![allow(Right::ReadProject)];
    let (slow, quick) = (desk.join("slow", sees()), desk.join("quick", sees()));
    // Первая правка — до подписки: дальше документ всё время «не сохранён», и новостей ровно по одной на правку.
    window.send("first", vec![turn(&clips[0], 1.0)]).unwrap();
    for client in [&slow, &quick] {
        client.listen(&[Topic::Document]);
    }
    let (mut slow_copy, mut quick_copy) = (Mirror::read(&slow), Mirror::read(&quick));
    for step in 0..20_u32 {
        let clip = &clips[step as usize % 3];
        let edit = vec![fade(clip, f64::from(step) + 1.0)];
        window.send(&format!("step-{step}"), edit).unwrap();
        let heard = quick.hear();
        quick_copy
            .follow(&quick, &heard)
            .expect("быстрый ничего не теряет");
    }
    assert_eq!(quick_copy.objects, Mirror::read(&quick).objects);

    let heard = slow.hear();
    let gap = heard.gap.clone().unwrap();
    assert_eq!(gap.topics, [Topic::Document]);
    assert_eq!(
        gap.lost.unwrap() + heard.events.len() as u64,
        20,
        "сосчитано каждое"
    );
    slow_copy
        .follow(&slow, &heard)
        .expect_err("нужен новый снимок");
    let mut slow_copy = Mirror::read(&slow);
    window.send("last", vec![fade(&clips[0], 99.0)]).unwrap();
    slow_copy.follow(&slow, &slow.hear()).unwrap();
    assert_eq!(slow_copy.objects, Mirror::read(&slow).objects);
    assert_eq!(slow.opacity(&clips[0]), 99.0);
}
