//! Проект целиком: другой вместо нынешнего, запись в файл, ответы служб и их опоздания.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    desk::{Client, Desk, clips, fade, film, mark, opened, package, settings},
    falling::{Crashes, Falling},
};
use document::{
    editor::{AutosaveScope, DocumentOrigin, SaveState, SaveTarget},
    project_file::{decode, encode},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{sync::Arc, time::SystemTime};

const WRITTEN: SystemTime = SystemTime::UNIX_EPOCH;

fn one() -> (Desk, Client, Vec<String>) {
    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    (desk, ann, clips)
}

/// Открыли другой проект. Клиенты узнали об этом разрывом, жестов больше нет, прежние версии и ключи за новые не принимаются,
/// а счёт версий идёт дальше.
#[test]
fn another_project_is_another_world() {
    let (desk, ann, clips) = one();
    ann.listen(&[Topic::Document]);
    let seen = ann
        .send("fade", vec![fade(&clips[0], 40.0)])
        .unwrap()
        .revision;
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 10.0)]).unwrap();
    let former = ann.situation().project;

    let project = desk.host.open(opened(film())).unwrap();
    assert_ne!(project, former);
    let first = desk.revision();
    assert!(first > seen, "номер версии не повторяется");
    let heard = ann.hear();
    let gap = heard.gap.unwrap();
    assert_eq!(gap.project, Some(project.clone()));
    assert!(heard.events.is_empty());
    let situation = ann.situation();
    assert_eq!((situation.project, situation.gesture), (project, None));
    assert!(!situation.can_undo);

    let stale = ann
        .edit(package("stale", seen, vec![fade(&clips[0], 50.0)]))
        .unwrap_err();
    assert_eq!(stale.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    let commit = ann.commit(1, 1, "commit").unwrap_err();
    assert_eq!(commit.reason.as_deref(), Some(reasons::GESTURE_OVER));
    let before = desk.document();
    let again = ann.edit(package(
        "fade",
        Revision(seen.0 - 1),
        vec![fade(&clips[0], 40.0)],
    ));
    assert_eq!(code(again).1, reasons::OPERATION_OF_FORMER_PROJECT);
    assert_eq!(desk.document(), before);
    // Старую версию прежнего проекта не прочитать, как ни проси.
    let at = ann.read_as(
        "project.get",
        json!({}),
        DocumentState::Confirmed,
        Some(seen),
    );
    assert_eq!(code(at).1, reasons::PROJECT_REPLACED);
    ann.send("new", vec![fade(&clips[0], 60.0)]).unwrap();
}

/// Согласие расстаться с открытым проектом, в котором терять нечего.
fn nothing(desk: &Desk) -> Parting {
    Parting::losing_nothing(desk.host.project_turn())
}

/// Согласились расстаться с одним проектом, а открыт уже другой. К нему согласие не относится: ни когда счёт работы у них сошёлся, ни когда
/// терять в нём нечего.
#[test]
fn consent_to_leave_a_project_is_not_about_the_next_one() {
    let (desk, ann, clips) = one();
    let mut agreed = vec![nothing(&desk), desk.host.parting_with_all()];
    ann.send("seen", vec![fade(&clips[0], 40.0)]).unwrap();
    agreed.push(desk.host.parting_with_all());
    desk.host.open(opened(film())).unwrap();
    // Другой проект дошёл ровно до того же места по счёту.
    agreed.extend(agreed.clone().into_iter().map(|former| Parting {
        may_lose: desk.host.parting_with_all().may_lose,
        ..former
    }));
    let project = ann.situation().project;
    for parting in agreed {
        let refused = desk.host.open_losing(opened(film()), parting);
        let refused = refused.unwrap_err();
        assert_eq!(refused.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
        assert_eq!(ann.situation().project, project, "{parting:?}");
    }
    desk.host
        .open_losing(opened(film()), nothing(&desk))
        .unwrap();
}

/// «Открыть, если терять нечего» верит не тому, что видели раньше, а тому, что есть под замком: правка, успевшая выйти, цела.
#[test]
fn a_project_with_unsaved_work_is_not_replaced_by_the_careful_way() {
    let (desk, ann, clips) = one();
    desk.host
        .open_losing(opened(film()), nothing(&desk))
        .unwrap();
    ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    assert_eq!(desk.host.file_state(), FileState::Unsaved);
    let (before, project) = (desk.document(), ann.situation().project);
    let refused = desk
        .host
        .open_losing(opened(film()), nothing(&desk))
        .unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some(reasons::PROJECT_UNSAVED));
    assert_eq!(desk.document(), before);
    assert_eq!(ann.situation().project, project);
    // Записали — терять стало нечего.
    let begin = desk.host.begin_save(SaveTarget::OwnFile, Cause::kernel());
    assert!(desk.host.complete_save(begin.unwrap().ticket, WRITTEN));
    desk.host
        .open_losing(opened(film()), nothing(&desk))
        .unwrap();
    assert_ne!(ann.situation().project, project);
}

/// Человек согласился расстаться с тем, что видел. Правка, вышедшая после его ответа, в это согласие не входит.
#[test]
fn consent_to_lose_a_version_does_not_cover_the_next_one() {
    let (desk, ann, clips) = one();
    ann.send("seen", vec![fade(&clips[0], 40.0)]).unwrap();
    let agreed = desk.host.parting_with_all();
    ann.send("late", vec![fade(&clips[0], 50.0)]).unwrap();
    let before = desk.document();
    let refused = desk.host.open_losing(opened(film()), agreed).unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some(reasons::PROJECT_UNSAVED));
    assert_eq!(desk.document(), before);
    let agreed = desk.host.parting_with_all();
    desk.host.open_losing(opened(film()), agreed).unwrap();
    assert_ne!(desk.document(), before);
}

/// Порт программы живёт внутри сессии и держит её слабой рукояткой: закрытая сессия отпускается целиком.
#[test]
fn a_weak_handle_does_not_keep_the_session() {
    let desk = Desk::new();
    let weak = desk.host.weak();
    assert_eq!(weak.upgrade().unwrap().revision(), desk.revision());
    drop(desk);
    assert!(weak.upgrade().is_none());
    assert!(WeakHost::default().upgrade().is_none());
}

/// Правку готовили для одного проекта, а выпускать пришлось бы уже в другой. Она в него не попадает, даже если версию никто
/// не называл.
#[test]
fn an_edit_in_flight_does_not_land_in_the_next_project() {
    let (desk, ann, clips) = one();
    let edit = package("late", desk.revision(), vec![fade(&clips[0], 40.0)]);
    std::thread::scope(|threads| {
        let (clock, session, window) = (desk.clock.clone(), desk.session.clone(), desk.window);
        let client = ann.clone();
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.edit(edit)
        });
        let stopped = desk.clock.wait_until_stopped();
        desk.host.open(opened(film())).unwrap();
        drop(stopped);
        assert_eq!(code(running.join().unwrap()).1, reasons::PROJECT_REPLACED);

        let clock = desk.clock.clone();
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(2);
            session.run(window, &Package::default(), |batch| {
                let at = document::model::time::Time::from_ticks(1);
                batch
                    .run(document::editor::EditorCommand::AddMarker { at })
                    .map(drop)
            })
        });
        let stopped = desk.clock.wait_until_stopped();
        desk.host.open(opened(film())).unwrap();
        drop(stopped);
        let Err(Refused::ByKernel(refusal)) = running.join().unwrap() else {
            panic!("ждали отказа ядра");
        };
        assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    });
    assert!(desk.document().markers().is_empty());
}

/// Файл пишут из подтверждённого, а правка, вышедшая тем временем, честно остаётся несохранённой. Клиенты узнают и о том и о
/// другом, а из файла открывается ровно записанное.
#[test]
fn a_save_writes_what_was_confirmed() {
    let (desk, ann, clips) = one();
    ann.listen(&[Topic::Document]);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[1], 1.0)]).unwrap();
    let first = ann.situation().revision;
    let begin = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    assert_eq!(*begin.snapshot, desk.document(), "чужой пробы в файле нет");
    assert!(
        desk.host
            .begin_save(SaveTarget::OwnFile, Cause::kernel())
            .is_none(),
        "две записи сразу ни к чему"
    );
    assert_eq!(ann.situation().file, FileState::Saving);
    ann.commit(1, 1, "fade").unwrap();
    assert!(desk.host.complete_save(begin.ticket, WRITTEN));
    let news = ann.news();
    let saved = news
        .iter()
        .position(|body| matches!(body, EventBody::Saved { revision, .. } if *revision == first));
    let unsaved = news
        .iter()
        .rposition(|body| matches!(body, EventBody::Unsaved { .. }));
    assert!(saved.unwrap() < unsaved.unwrap(), "{news:?}");
    assert_eq!(ann.situation().file, FileState::Unsaved);
    let read = |state| {
        let page = ann
            .read_as("object.get", json!({ "object": clips[1] }), state, None)
            .unwrap();
        (
            page.revision,
            page.items["look"]["opacity"].as_f64().unwrap(),
        )
    };
    let (in_file, now) = (read(DocumentState::Saved), read(DocumentState::Confirmed));
    assert_eq!(in_file.0, first);
    assert!(in_file.1 > 1.0);
    assert_eq!(now.1, 1.0);
    let bytes = encode(&*begin.snapshot).unwrap();
    let back = Opened {
        document: decode(&bytes).unwrap(),
        origin: DocumentOrigin::File {
            written_at: Some(WRITTEN),
            identity: begin.identity,
        },
        variants: begin.variants.clone(),
        untied: Vec::new(),
    };
    let project = ann.situation().project;
    assert_eq!(
        desk.host.open(back).unwrap(),
        project,
        "проект тот же самый"
    );
    assert_eq!(desk.document(), *begin.snapshot);
    assert_eq!(ann.situation().file, FileState::Saved);
}

/// Вернулись к записанному — снова сохранено. Файла ещё не было — говорить «сохранено» не о чем.
#[test]
fn coming_back_to_the_file_is_told() {
    let (desk, ann, clips) = one();
    let saved = |ann: &Client| {
        let news = ann.news();
        news.iter()
            .any(|body| matches!(body, EventBody::Saved { .. }))
    };
    let never = ann.read_as("project.get", json!({}), DocumentState::Saved, None);
    assert_eq!(code(never).1, reasons::NEVER_SAVED);
    ann.listen(&[Topic::Document]);
    ann.send("one", vec![fade(&clips[0], 40.0)]).unwrap();
    ann.undo("undo one", desk.revision()).unwrap();
    assert!(!saved(&ann));
    let begin = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    desk.host.complete_save(begin.ticket, WRITTEN);
    assert!(saved(&ann));
    ann.send("two", vec![fade(&clips[0], 40.0)]).unwrap();
    assert!(!saved(&ann));
    ann.undo("undo two", desk.revision()).unwrap();
    assert!(saved(&ann));
    assert_eq!(ann.situation().file, FileState::Saved);
}

/// Запись под другим именем делает отдельный проект: у него своя личность, а операции и отмены остаются при клиентах.
#[test]
fn a_copy_has_a_name_of_its_own() {
    let (desk, ann, clips) = one();
    let own = ann.situation().project;
    let done = ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    let edit = package(
        "fade",
        Revision(done.revision.0 - 1),
        vec![fade(&clips[0], 40.0)],
    );
    let begin = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    desk.host.complete_save(begin.ticket, WRITTEN);
    assert_eq!(ann.situation().project, own);
    let copy = desk
        .host
        .begin_save(SaveTarget::OtherFile, Cause::kernel())
        .unwrap();
    desk.host.complete_save(copy.ticket, WRITTEN);
    assert_ne!(ann.situation().project, own);
    assert!(
        ann.edit(edit).unwrap().repeated,
        "мир тот же, и ключи действуют"
    );
    ann.undo("undo", desk.revision()).unwrap();
}

/// Запись не удалась, а потом ответила запись прежнего проекта: ни та ни другая нового документа сохранённым не делает.
#[test]
fn a_failed_or_foreign_save_saves_nothing() {
    let (desk, ann, clips) = one();
    ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    let failed = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    assert!(desk.host.fail_save(failed.ticket));
    assert_eq!(ann.situation().file, FileState::Failed);
    let late = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    desk.host.open(opened(film())).unwrap();
    ann.send("again", vec![fade(&clips[0], 40.0)]).unwrap();
    assert!(!desk.host.complete_save(late.ticket, WRITTEN));
    assert_eq!(ann.situation().file, FileState::Unsaved);
}

/// Почему в файл не записать, клиент узнаёт событием, один раз на беду, а пришедший позже — из обстановки. К другому проекту
/// прежняя беда не относится.
#[test]
fn a_trouble_with_the_file_is_told_once() {
    let (desk, ann, _) = one();
    ann.listen(&[Topic::Document]);
    let told = |ann: &Client| -> Vec<Option<String>> {
        let news = ann.news().into_iter();
        news.filter_map(|body| match body {
            EventBody::FileTrouble { reason, .. } => Some(reason),
            _ => None,
        })
        .collect()
    };
    let trouble = Some(reasons::FILE_CHANGED_OUTSIDE.to_owned());
    for _ in 0..2 {
        desk.host
            .tell_file_trouble(Some(reasons::FILE_CHANGED_OUTSIDE));
    }
    assert_eq!(told(&ann), std::slice::from_ref(&trouble));
    assert_eq!(ann.situation().file_trouble, trouble);
    desk.host.tell_file_trouble(None);
    assert_eq!(told(&ann), [None]);
    assert_eq!(ann.situation().file_trouble, None);
    desk.host
        .tell_file_trouble(Some(reasons::FILE_OPEN_ELSEWHERE));
    desk.host.open(opened(film())).unwrap();
    assert_eq!(ann.situation().file_trouble, None);
}

/// Автосохранение случается посреди чужого жеста и пишет без него.
#[test]
fn an_autosave_does_not_take_what_is_in_hand() {
    let (desk, ann, clips) = one();
    ann.send("fade", vec![fade(&clips[0], 40.0)]).unwrap();
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![mark(0.5)]).unwrap();
    let Some(AutosaveStart::Project(begin)) = desk.host.begin_autosave(AutosaveScope::Everything)
    else {
        panic!("есть что записать");
    };
    assert!(begin.snapshot.markers().is_empty());
    desk.host.complete_save(begin.ticket, WRITTEN);
    let view = desk.session.view(desk.window).unwrap();
    assert_eq!(view.file, SaveState::Saved);
}

fn falling() -> (Desk, Client, Falling) {
    let scene = Falling::new();
    let desk = Desk::with(scene.project.clone(), settings(), Arc::new(NothingHere));
    let ann = desk.editor("ann");
    (desk, ann, scene)
}

/// Правке не хватило ответа физики. Клиент узнаёт, чего ждать, а когда ответ окончательный — что его дождались. Промежуточные
/// ответы его не будят, и та же просьба потом проходит.
#[test]
fn a_client_is_told_when_its_answers_are_ready() {
    let (desk, ann, scene) = falling();
    let bob = desk.editor("bob");
    ann.listen(&[Topic::Frames]);
    bob.listen(&common::EVERY_TOPIC);
    let edit = package("hold", desk.revision(), vec![scene.hold_on()]);
    let refusal = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NotReady);
    assert_eq!(
        refusal.details["waiting_for"][0]["clip"],
        json!(scene.boxed)
    );
    assert_eq!(desk.host.awaited().len(), 1, "службы знают, что считать");

    let view = desk.session.view(desk.window).unwrap();
    let rough = Falling::still_falls(&view.knowledge, &view.confirmed);
    assert!(desk.host.learn(&view.learned(rough.clone())));
    assert_eq!(ann.news(), []);
    let ready = Falling::fell_by(&rough, &view.confirmed, 100.0);
    assert!(desk.host.learn(&view.learned(ready.clone())));
    let told = EventBody::AnswersReady {
        to: ann.id(),
        waited: common::operation("hold"),
    };
    assert_eq!(ann.news(), [told]);
    assert!(desk.host.awaited().is_empty());
    let others = bob.news();
    assert!(
        !others
            .iter()
            .any(|body| matches!(body, EventBody::AnswersReady { .. }))
    );
    assert!(desk.host.learn(&view.learned(ready)));
    assert_eq!(ann.news(), [], "второй раз об одном не говорят");
    ann.edit(edit).unwrap();
}

/// Ответы пришли ровно тогда, когда отказ уже составили, а запомнить просьбу ещё не успели. Клиент о них всё равно узнаёт.
#[test]
fn answers_that_come_with_the_refusal_are_not_missed() {
    let (desk, ann, scene) = falling();
    ann.listen(&[Topic::Document]);
    let edit = package("hold", desk.revision(), vec![scene.hold_on()]);
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            clock.stop_me_before_entry(3);
            client.edit(edit)
        });
        let stopped = desk.clock.wait_until_stopped();
        let view = desk.session.view(desk.window).unwrap();
        let ready = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
        assert!(desk.host.learn(&view.learned(ready)));
        drop(stopped);
        let refusal = running.join().unwrap().unwrap_err();
        assert_eq!(refusal.code, RefusalCode::NotReady);
    });
    assert!(matches!(ann.news()[..], [EventBody::AnswersReady { .. }]));
}

/// Расчёт упал, пока чужой жест перекладывали на новую версию. Жест снят, и хозяин знает почему, а документ и та правка, из-за
/// которой его перекладывали, целы.
#[test]
fn a_crash_under_a_gesture_costs_only_the_gesture() {
    let (desk, ann, scene) = falling();
    let bob = desk.editor("bob");
    let view = desk.session.view(desk.window).unwrap();
    let ready = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    desk.host.learn(&view.learned(ready.clone()));
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![scene.hold_on()]).unwrap();
    ann.listen(&[Topic::Clients]);
    desk.host
        .learn(&view.learned(Crashes::known(&ready, &view.confirmed)));
    let done = bob.send("fade", vec![fade(&scene.boxed, 40.0)]).unwrap();
    assert_eq!(desk.revision(), done.revision);
    assert_eq!(ann.situation().gesture, None);
    let news = ann.news();
    let refused = news.iter().find_map(|body| match body {
        EventBody::Refused { refusal } => Some(refusal),
        _ => None,
    });
    let refusal = refused.unwrap_or_else(|| panic!("хозяину жеста не сказали: {news:?}"));
    assert_eq!(refusal.reason.as_deref(), Some(reasons::GESTURE_LOST));
    assert_eq!(refusal.details["why"], json!(reasons::CRASHED));
    assert!(!desk.host.is_damaged());
    let answer = ann.send("next", vec![fade(&scene.boxed, 50.0)]).unwrap();
    assert!(answer.revision > done.revision);
}

/// Под рукой годится и прошлый ответ, а подтвердить по нему нельзя.
#[test]
fn a_gesture_is_not_confirmed_on_a_rough_answer() {
    let (desk, ann, scene) = falling();
    let view = desk.session.view(desk.window).unwrap();
    let rough = Falling::still_falls(&view.knowledge, &view.confirmed);
    desk.host.learn(&view.learned(rough.clone()));
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![scene.hold_on()]).unwrap();
    let refusal = ann.commit(1, 1, "commit").unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NotReady);
    assert!(refusal.may_retry());
    ann.listen(&[Topic::Document]);
    let ready = Falling::fell_by(&rough, &view.confirmed, 100.0);
    desk.host.learn(&view.learned(ready));
    assert!(matches!(ann.news()[..], [EventBody::AnswersReady { .. }]));
    // Ответ изменил то, что под рукой: сперва клиент видит новое место.
    let recounted = ann.commit(1, 1, "commit").unwrap_err();
    assert_eq!(
        recounted.reason.as_deref(),
        Some(reasons::GESTURE_RECOUNTED)
    );
    ann.commit(1, 1, "seen").unwrap();
}

/// Клиент бросил жест, не дождавшись ответов. Службам больше незачем спешить, а ему — слушать о брошенном.
#[test]
fn a_dropped_gesture_waits_for_nothing() {
    let (desk, ann, scene) = falling();
    let view = desk.session.view(desk.window).unwrap();
    let rough = Falling::still_falls(&view.knowledge, &view.confirmed);
    desk.host.learn(&view.learned(rough.clone()));
    ann.listen(&[Topic::Document]);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![scene.hold_on()]).unwrap();
    let refusal = ann.commit(1, 1, "commit").unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NotReady);
    assert_eq!(desk.host.awaited().len(), 1);
    ann.ask(Request::Gesture(GestureStep::Cancel {
        gesture: GestureId(1),
    }));
    assert!(desk.host.awaited().is_empty());
    let ready = Falling::fell_by(&rough, &view.confirmed, 100.0);
    desk.host.learn(&view.learned(ready));
    assert_eq!(ann.news(), []);
}

/// Служба досчитала для проекта, которого уже нет. К новому её ответы не относятся.
#[test]
fn late_answers_do_not_reach_the_next_project() {
    let (desk, _, scene) = falling();
    let view = desk.session.view(desk.window).unwrap();
    let late = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    desk.host.open(opened(scene.project)).unwrap();
    assert!(!desk.host.learn(&view.learned(late)));
    let now = desk.session.view(desk.window).unwrap();
    assert!(now.knowledge.bodies_of(&now.confirmed).is_none());
}

/// Работа для документа закончилась уже в другом проекте: её результат не принят, хотя версии остальных входов совпали.
/// Ответы, которые она несла, документ не узнаёт.
#[test]
fn a_job_of_the_former_project_is_outdated() {
    let (desk, _, scene) = falling();
    let versions = InputVersions::from([("media:1".to_owned(), 4)]);
    let order = || JobOrder {
        versions: versions.clone(),
        ..JobOrder::new("physics.solve", Priority::Interactive)
    };
    let kinds = ["physics.solve"];
    let view = desk.session.view(desk.window).unwrap();
    let learned = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    desk.host.order_job(order()).unwrap();
    let run = desk.host.start_next_job(&kinds).unwrap();
    desk.host.open(opened(scene.project)).unwrap();
    let inputs = |_: &_, _: &_| versions.clone();
    let teach = |run, learned: &Learned| {
        let end = JobEnd {
            told: None,
            inputs: &inputs,
            learned: Some(learned),
        };
        desk.host.finish_job_with(run, &end)
    };
    let settled = teach(run, &view.learned(learned));
    assert_eq!(settled, Settled::Outdated);

    let view = desk.session.view(desk.window).unwrap();
    assert!(view.knowledge.bodies_of(&view.confirmed).is_none());
    desk.host.order_job(order()).unwrap();
    let run = desk.host.start_next_job(&kinds).unwrap();
    let learned = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    let settled = teach(run, &view.learned(learned));
    assert_eq!(settled, Settled::Accepted);
    let view = desk.session.view(desk.window).unwrap();
    assert!(view.knowledge.bodies_of(&view.confirmed).is_some());
}

/// Видео записано в файл, и проект, который открыли вместо прежнего, его не отменяет. Версия, с которой его считали, видна в
/// самой работе.
#[test]
fn a_job_whose_result_stands_alone_outlives_its_project() {
    let desk = Desk::new();
    let input = JobInput {
        variant: VariantId(1),
        revision: desk.revision(),
    };
    let order = |result| JobOrder {
        input: Some(input),
        result,
        ..JobOrder::new("export.video", Priority::Background)
    };
    let mut settled = Vec::new();
    for result in [ResultIs::ForItsProject, ResultIs::OnItsOwn] {
        desk.host.order_job(order(result)).unwrap();
        let run = desk.host.start_next_job(&["export.video"]).unwrap();
        assert_eq!(run.input(), Some(input));
        desk.host.open(opened(film())).unwrap();
        let none = InputVersions::new();
        settled.push(desk.host.finish_job(run, Outcome::Done(None), &none));
    }
    assert_eq!(settled, [Settled::Outdated, Settled::Accepted]);
}

/// Пока чужих нет, прежних версий никто не хранит. Пришёл первый — хранят, ушёл последний и вышел его срок — забыли, и
/// вернуться за ними некому.
#[test]
fn old_versions_are_kept_only_for_guests() {
    let desk = Desk::new();
    let clips = clips(&desk.document());
    let owner = desk.owner();
    let seen = desk.revision();
    owner.send("alone", vec![fade(&clips[0], 40.0)]).unwrap();
    let old = |client: &Client, at| {
        client.read_as("project.get", json!({}), DocumentState::Confirmed, Some(at))
    };
    assert_eq!(code(old(&owner, seen)).1, reasons::REVISION_FORGOTTEN);
    let ann = desk.editor("ann");
    let seen = desk.revision();
    ann.send("two", vec![fade(&clips[0], 50.0)]).unwrap();
    old(&ann, seen).unwrap();
    desk.session.disconnect(ann.link);
    desk.host.tick();
    old(&owner, seen).unwrap();
    // Срок, который ядро ждёт ушедшего, вышел.
    desk.clock.pass(1000);
    desk.host.tick();
    assert_eq!(code(old(&owner, seen)).1, reasons::REVISION_FORGOTTEN);
}

/// Записанный отдельной копией тот же проект получает новую личность. Об этом говорят каждому, на какие бы темы он ни
/// подписался: по личности после перезапуска редактора узнают, тот ли проект открыт. Запись в свой файл личности не меняет.
#[test]
fn a_copy_of_the_project_is_told_by_its_new_identity() {
    let (desk, ann, _) = one();
    let guest = desk.join("guest", Vec::new());
    guest.listen(&[Topic::Playback]);
    ann.listen(&[Topic::Document]);
    let former = ann.situation().project;
    let renames = |client: &Client| {
        let news = client.news().into_iter();
        news.filter_map(|body| match body {
            EventBody::ProjectRenamed { project } => Some(project),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    let save = |target| {
        let begin = desk.host.begin_save(target, Cause::kernel()).unwrap();
        assert!(desk.host.complete_save(begin.ticket, WRITTEN));
    };
    save(SaveTarget::OwnFile);
    assert_eq!(renames(&ann), []);
    save(SaveTarget::OtherFile);
    let now = ann.situation().project;
    assert_ne!(now, former);
    assert_eq!(renames(&ann), std::slice::from_ref(&now));
    assert_eq!(renames(&guest), [now]);
}
