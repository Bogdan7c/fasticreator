//! Право с условием «спросить»: клиент ждёт, владелец решает, и согласие даёт ровно то, о чём спрашивали.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    desk::{Client, Desk, clips, command, everything, fade, package, settings},
    falling::Falling,
    grant,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::Arc;

fn asker() -> (Desk, Client, Vec<String>) {
    let desk = Desk::new();
    let rights = vec![
        allow(Right::ReadProject),
        grant(Right::EditDirectly, Decision::Ask),
    ];
    let ann = desk.join("ann", rights);
    let clips = clips(&desk.document());
    (desk, ann, clips)
}

fn answer(desk: &Desk, answer: Answer) {
    let questions = desk.session.questions(desk.window).unwrap();
    let [question] = questions.as_slice() else {
        panic!("ждали одного вопроса: {questions:?}");
    };
    assert_eq!(question.right, Right::EditDirectly);
    desk.session
        .answer(desk.window, question.id, answer)
        .unwrap();
}

/// Разрешили один раз — прошла одна правка. Ключ у неё прежний: отказ «спросили владельца» ответом на неё не считается.
#[test]
fn one_consent_lets_one_edit_through() {
    let (desk, ann, clips) = asker();
    let start = desk.revision();
    let edit = package("first", start, vec![fade(&clips[0], 40.0)]);
    let refusal = ann.edit(edit.clone()).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
    assert_eq!(refusal.reason.as_deref(), Some(reasons::OWNER_ASKED));
    assert_eq!(desk.revision(), start);
    answer(&desk, Answer::Once);
    ann.edit(edit.clone()).unwrap();
    assert!(
        ann.edit(edit).unwrap().repeated,
        "повтор согласия не тратит"
    );
    let next = package("second", desk.revision(), vec![fade(&clips[0], 50.0)]);
    let refusal = ann.edit(next.clone()).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::No);
    assert_eq!(ann.edit(next).unwrap_err().code, RefusalCode::Forbidden);
}

/// Правке ответили «физика ещё не посчитана, повтори»: ничего не сделано, и владельца второй раз не спрашивают. Когда она
/// прошла, согласие кончилось.
#[test]
fn a_consent_waits_for_the_retry_that_was_asked_for() {
    let scene = Falling::new();
    let desk = Desk::with(scene.project.clone(), settings(), Arc::new(NothingHere));
    let mut rights = everything();
    rights.retain(|right| right.right != Right::EditDirectly);
    rights.push(grant(Right::EditDirectly, Decision::Ask));
    let ann = desk.join("ann", rights);
    let hold = package("hold", desk.revision(), vec![scene.hold_on()]);
    let asked = ann.edit(hold.clone()).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::Once);
    for _ in 0..2 {
        assert_eq!(
            ann.edit(hold.clone()).unwrap_err().code,
            RefusalCode::NotReady
        );
    }
    assert_eq!(desk.session.questions(desk.window).unwrap(), []);
    let view = desk.session.view(desk.window).unwrap();
    let fell = Falling::fell_by(&view.knowledge, &view.confirmed, 100.0);
    assert!(desk.host.learn(&view.learned(fell)));
    ann.edit(hold.clone()).unwrap();
    assert!(ann.edit(hold).unwrap().repeated);
    let next = package("next", desk.revision(), vec![scene.hold_on()]);
    assert_eq!(
        ann.edit(next).unwrap_err().code,
        RefusalCode::NeedsConfirmation
    );
}

/// Примерка спрашивает о том же, о чём спросила бы сама правка, и согласие на неё не тратится: его хватает на правку следом.
#[test]
fn a_consent_to_a_trial_is_good_for_the_edit() {
    let (desk, ann, clips) = asker();
    let edit = package("edit", desk.revision(), vec![fade(&clips[0], 40.0)]);
    let dry = Edit {
        mode: EditMode::DryRun,
        ..edit.clone()
    };
    let asked = ann.edit(dry.clone()).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::Once);
    ann.edit(dry.clone()).unwrap();
    ann.edit(dry).unwrap();
    ann.edit(edit).unwrap();
    let next = package("next", desk.revision(), vec![fade(&clips[0], 50.0)]);
    assert_eq!(
        ann.edit(next).unwrap_err().code,
        RefusalCode::NeedsConfirmation
    );
}

/// О жесте владельца спрашивают один раз, когда рука нажала: пробы и подтверждение идут по тому же ответу.
#[test]
fn one_consent_covers_the_whole_gesture() {
    let (desk, ann, clips) = asker();
    let asked = ann.begin(1).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::Once);
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 40.0)]).unwrap();
    ann.show(1, 2, vec![fade(&clips[0], 41.0)]).unwrap();
    ann.commit(1, 2, "drag").unwrap();
    assert_eq!(desk.session.questions(desk.window).unwrap(), []);
    assert_eq!(ann.opacity(&clips[0]), 41.0);
    let asked = ann.begin(2).unwrap_err();
    assert_eq!(
        asked.code,
        RefusalCode::NeedsConfirmation,
        "согласие было на один жест"
    );
}

/// Файл под рукой — отдельное право: проба без него не проходит, а отозванное до подтверждения в документ не пускает.
#[test]
fn a_file_in_hand_needs_its_own_right() {
    let desk = Desk::new();
    let rights = vec![allow(Right::ReadProject), allow(Right::EditDirectly)];
    let ann = desk.join("ann", rights.clone());
    let path = std::env::current_exe().unwrap();
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    let add = || vec![command("media.add", json!({ "file": file }))];
    ann.begin(1).unwrap();
    let refusal = ann.show(1, 1, add()).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    let set = |rights| {
        let ann = common::connector("ann");
        desk.session
            .set_rights(desk.window, &ann, common::rights(rights))
            .unwrap();
    };
    set([rights.clone(), vec![allow(Right::ReadFiles)]].concat());
    ann.show(1, 2, add()).unwrap();
    set(rights);
    let start = desk.document();
    let refusal = ann.commit(1, 2, "commit").unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
    assert_eq!(desk.document(), start);
}

/// Номер вопроса программа тоже помнит: ждать по нему ответ после перезапуска она не должна на чужой вопрос.
#[test]
fn questions_are_numbered_from_the_given_one() {
    let numbered = kernel::Settings {
        handles_from: 500,
        ..settings()
    };
    let desk = Desk::with(common::desk::film(), numbered, Arc::new(NothingHere));
    let ann = desk.join("ann", vec![grant(Right::EditDirectly, Decision::Ask)]);
    let edit = package("first", desk.revision(), Vec::new());
    assert_eq!(
        ann.edit(edit).unwrap_err().code,
        RefusalCode::NeedsConfirmation
    );
    let questions = desk.session.questions(desk.window).unwrap();
    assert_eq!(questions[0].id, QuestionId(501));
}

/// Согласие «один раз» на чтение — на это самое чтение: другому запросу той же ветки и тому же с другим входом оно не
/// достаётся.
#[test]
fn one_consent_to_a_reading_serves_that_reading_only() {
    let desk = Desk::new();
    let ann = desk.join("ann", vec![grant(Right::ReadProject, Decision::Ask)]);
    let asked = ann.read("project.get", json!(null)).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    let questions = desk.session.questions(desk.window).unwrap();
    desk.session
        .answer(desk.window, questions[0].id, Answer::Once)
        .unwrap();

    let other = ann.read("clip.list", json!(null)).unwrap_err();
    assert_eq!(other.code, RefusalCode::NeedsConfirmation);
    ann.read("project.get", json!(null)).unwrap();
    let again = ann.read("project.get", json!(null)).unwrap_err();
    assert_eq!(again.code, RefusalCode::NeedsConfirmation);
}

/// Подписка открыта раньше временного права. Право открыло тему, вышел срок — тема отозвана, и новое согласие её само не
/// открывает: подписываются заново.
#[test]
fn a_subscription_older_than_a_temporary_right_is_cut_when_it_ends() {
    let desk = Desk::new();
    let ann = desk.join("ann", vec![grant(Right::ReadProject, Decision::Ask)]);
    let owner = desk.owner();
    let clips = clips(&desk.document());
    ann.listen(&[Topic::Document]);
    let allow_for_a_minute = || {
        let asked = ann.read("project.get", json!(null)).unwrap_err();
        assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
        let questions = desk.session.questions(desk.window).unwrap();
        let minute = Answer::For(std::time::Duration::from_secs(60));
        desk.session
            .answer(desk.window, questions[0].id, minute)
            .unwrap();
    };
    let edits_heard = |key: &str, opacity: f64| {
        owner.send(key, vec![fade(&clips[0], opacity)]).unwrap();
        let news = ann.news().into_iter();
        news.filter(|body| body.topic() == Topic::Document).count()
    };

    allow_for_a_minute();
    assert!(edits_heard("first", 40.0) > 0);
    desk.clock.pass(120);
    assert_eq!(edits_heard("second", 41.0), 0, "срок вышел");
    allow_for_a_minute();
    assert_eq!(edits_heard("third", 42.0), 0, "прежняя подписка отозвана");
    ann.listen(&[Topic::Document]);
    assert!(edits_heard("fourth", 43.0) > 0);
}

/// Пока о чтении ещё надо спрашивать, снимок состояния о ветке молчит так же, как при запрете.
#[test]
fn the_situation_says_nothing_of_a_branch_that_is_still_to_be_asked_about() {
    let desk = Desk::new();
    let ann = desk.join("ann", vec![grant(Right::ReadProject, Decision::Ask)]);
    let owner = desk.owner();
    let clips = clips(&desk.document());
    owner.send("edit", vec![fade(&clips[0], 40.0)]).unwrap();
    assert_eq!(ann.situation().revision, Revision(0));
    let asked = ann.read("project.get", json!(null)).unwrap_err();
    assert_eq!(asked.code, RefusalCode::NeedsConfirmation);
    let questions = desk.session.questions(desk.window).unwrap();
    let minute = Answer::For(std::time::Duration::from_secs(60));
    desk.session
        .answer(desk.window, questions[0].id, minute)
        .unwrap();
    assert_eq!(ann.situation().revision, desk.revision());
}
