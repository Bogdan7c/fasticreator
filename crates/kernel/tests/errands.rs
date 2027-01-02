//! Разрешение дела: всё, что живёт дольше одного вопроса, держится на том, кто просил, что просил и на каких правах.
//! Согласие «один раз» принадлежит своему действию, а вышедший срок отнимает то же самое, что и забранное право.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    desk::{Client, Desk, capability, command},
    folder::Folder,
    grant,
};
use document::model::{knowledge::Knowledge, project::Project};
use document::test_support::full_path;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// Два действия под одним правом: одно читает тексты, другое тоже, но это другое дело.
struct Readers;

impl Actions for Readers {
    fn list(&self) -> Vec<Capability> {
        let read = vec![Right::ReadContent];
        vec![
            capability("words.collect", CapabilityKind::Job, read.clone()),
            capability("words.forget", CapabilityKind::Action, read),
        ]
    }

    fn perform(&self, _: &Asked, action: &str, _: &Value) -> Result<Acted, Refusal> {
        if action == "words.forget" {
            return Ok(Acted::Done(Value::Null));
        }
        let order = JobOrder::new("words.collect", Priority::Background);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

fn asker() -> (Desk, Client) {
    let desk = Desk::acting(Arc::new(Readers));
    let rights = vec![
        allow(Right::ReadProject),
        grant(Right::ReadContent, Decision::Ask),
    ];
    let ann = desk.join("ann", rights);
    (desk, ann)
}

fn answer(desk: &Desk, answer: Answer) {
    let questions = desk.session.questions(desk.window).unwrap();
    let [question] = questions.as_slice() else {
        panic!("ждали одного вопроса: {questions:?}");
    };
    desk.session
        .answer(desk.window, question.id, answer)
        .unwrap();
}

fn refused_as(answer: Result<Value, Refusal>) -> RefusalCode {
    answer.unwrap_err().code
}

/// Разрешили один раз одно действие с одним входом. Другому действию согласие не достаётся, и тому же с другим входом тоже.
#[test]
fn one_consent_belongs_to_the_action_that_asked() {
    let (desk, ann) = asker();
    let input = json!({ "of": "first" });
    let asked = ann.act("collect", "words.collect", input.clone());
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::Once);

    let other = ann.act("forget", "words.forget", input.clone());
    assert_eq!(refused_as(other), RefusalCode::NeedsConfirmation);
    let changed = ann.act("changed", "words.collect", json!({ "of": "second" }));
    assert_eq!(refused_as(changed), RefusalCode::NeedsConfirmation);
    // Тот, кто спрашивал, своё получает.
    ann.act("collect", "words.collect", input).unwrap();
}

#[test]
fn one_consent_is_spent_once() {
    let (desk, ann) = asker();
    let input = json!({ "of": "first" });
    let asked = ann.act("collect", "words.collect", input.clone());
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::Once);
    ann.act("collect", "words.collect", input.clone()).unwrap();
    let again = ann.act("collect again", "words.collect", input);
    assert_eq!(refused_as(again), RefusalCode::NeedsConfirmation);
}

/// Вопрос называет само действие: владелец должен видеть, на что соглашается.
#[test]
fn a_question_names_the_action() {
    let (desk, ann) = asker();
    let asked = ann.act("collect", "words.collect", json!({}));
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    let questions = desk.session.questions(desk.window).unwrap();
    assert_eq!(questions[0].action.as_deref(), Some("words.collect"));
}

/// Разрешили на минуту — через две работа по этому разрешению результата не даёт, и новое согласие её не оживляет.
#[test]
fn a_passed_term_stops_the_job_like_a_taken_right() {
    let (desk, ann) = asker();
    let asked = ann.act("collect", "words.collect", json!({}));
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::For(Duration::from_secs(60)));
    ann.act("collect", "words.collect", json!({})).unwrap();
    let run = desk.host.start_next_job(&["words.collect"]).unwrap();

    desk.clock.pass(120);
    let settled = desk
        .host
        .finish_job(run, Outcome::Done(None), &InputVersions::new());
    assert_eq!(settled, Settled::Stopped);
}

/// Готовое из нескольких файлов ставят по одному, и срок может выйти между ними: следующий уже не встаёт.
#[test]
fn a_passed_term_stops_the_files_between_two_publications() {
    let (desk, ann) = asker();
    let asked = ann.act("collect", "words.collect", json!({}));
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::For(Duration::from_secs(60)));
    ann.act("collect", "words.collect", json!({})).unwrap();
    let run = desk.host.start_next_job(&["words.collect"]).unwrap();
    let nothing = |_: &Project, _: &Knowledge| InputVersions::new();
    desk.host.begin_publishing(&run, &nothing).unwrap();

    desk.clock.pass(120);
    let next = desk.host.begin_next_file(&run);
    assert!(matches!(next, Err(NotPublished::Stopped)), "{next:?}");
}

/// Перед шагом, который не отменить (ролик встаёт на своё место), спрашивают ядро. Оно само доводит сроки до нынешнего мига, даже
/// если о работе с тех пор никто не докладывал.
#[test]
fn a_step_that_cannot_be_undone_sees_the_term_that_has_just_passed() {
    let (desk, ann) = asker();
    let asked = ann.act("collect", "words.collect", json!({}));
    assert_eq!(refused_as(asked), RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::For(Duration::from_secs(60)));
    ann.act("collect", "words.collect", json!({})).unwrap();
    let run = desk.host.start_next_job(&["words.collect"]).unwrap();
    assert!(desk.host.is_still_wanted(&run));

    desk.clock.pass(120);
    assert!(!desk.host.is_still_wanted(&run));
}

/// То же о потоке событий: подписка обрывается вместе со сроком, и новое разрешение прежнюю не оживляет.
#[test]
fn a_passed_term_closes_the_stream() {
    let desk = Desk::new();
    let rights = vec![grant(Right::ReadProject, Decision::Ask)];
    let ann = desk.join("ann", rights);
    // Подписка сама не спрашивает: вопрос задаёт первое же чтение проекта.
    let asked = ann.read("clip.list", json!({ "kind": "video" }));
    assert_eq!(asked.unwrap_err().code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::For(Duration::from_secs(60)));
    let heard = ann.ask(Request::Subscribe(Subscribe {
        topics: vec![Topic::Document],
        after: None,
    }));
    let ServerMessage::Subscribed { closed, .. } = heard else {
        panic!("ждали подписки: {heard:?}");
    };
    assert!(closed.is_empty(), "{closed:?}");
    let _ = ann.news();

    let window = Client::new(desk.session.clone(), desk.window);
    let clips = common::desk::clips(&desk.document());
    let edit = |key: &str, x: f64| {
        let change = common::desk::fade(&clips[0], x);
        let package = common::desk::package(key, desk.revision(), vec![change]);
        window.edit(package).unwrap();
    };
    edit("within", 40.0);
    // Событие легло в очередь, пока смотреть было можно. Срок вышел, а потом то же разрешили снова.
    desk.clock.pass(120);
    let asked = ann.read("clip.list", json!({ "kind": "video" }));
    assert_eq!(asked.unwrap_err().code, RefusalCode::NeedsConfirmation);
    answer(&desk, Answer::For(Duration::from_secs(60)));
    edit("after", 50.0);
    // Прежнюю подписку это не оживило: ни старого, ни нового по ней не приходит.
    let news = ann.news();
    let edited = news
        .iter()
        .any(|body| matches!(body, EventBody::Edited { .. }));
    assert!(!edited, "{news:?}");
}

/// Проба жеста сверх права жеста требует и права на названный в ней файл. Повтор той же пробы спрашивает его снова: пока ответ шёл,
/// его могли забрать.
#[test]
fn a_repeated_preview_still_needs_the_right_of_its_file() {
    let folder = Folder::new("errand-preview");
    let film = folder.file("film.mp4", "film");
    let file = json!({ "name": "a.mp4", "path": film, "has_video": true, "duration": "1s" });
    let add = || vec![command("media.add", json!({ "file": file }))];
    let mut reading = allow(Right::ReadFiles);
    reading.scope.folders = vec![folder.place().display().to_string()];
    let editing = vec![allow(Right::ReadProject), allow(Right::EditDirectly)];
    let desk = Desk::new();
    let ann = desk.join("ann", [editing.clone(), vec![reading]].concat());
    ann.begin(1).unwrap();
    ann.show(1, 1, add()).unwrap();
    ann.show(1, 1, add()).unwrap();

    let ann_rights = common::rights(editing);
    desk.host.set_rights(&common::connector("ann"), ann_rights);
    let refusal = ann.show(1, 1, add()).unwrap_err();
    assert_eq!(refusal.missing_right, Some(Right::ReadFiles));
}

/// Версия и отмена ветки — тоже сведения о ней: кому читать проект нельзя, снимок состояния о них молчит.
#[test]
fn a_branch_one_may_not_read_is_not_described() {
    let desk = Desk::new();
    let ann = desk.join("ann", vec![allow(Right::EditDirectly)]);
    let path = full_path("/a.mp4");
    let file = json!({ "name": "a.mp4", "path": path, "has_video": true, "duration": "1s" });
    let bob = desk.editor("bob");
    bob.send("add", vec![command("media.add", json!({ "file": file }))])
        .unwrap();
    assert!(bob.situation().revision > Revision(0));
    let told = ann.situation();
    assert_eq!(
        (told.revision, told.can_undo, told.can_redo),
        (Revision(0), false, false)
    );
}

/// Владелец отключил программу, пока её работа шла. Заказчика ядро забыло, но работа владельца от этого не стала: службе называют прежнего, а продолжать за него не на чем.
#[test]
fn a_job_of_a_forgotten_client_does_not_become_the_owners() {
    let desk = Desk::acting(Arc::new(Readers));
    let rights = vec![allow(Right::ReadProject), allow(Right::ReadContent)];
    let ann = desk.join("ann", rights);
    ann.act("collect", "words.collect", json!({})).unwrap();
    let run = desk.host.start_next_job(&["words.collect"]).unwrap();

    desk.session.expel(desk.window, ann.id()).unwrap();
    assert_eq!(
        desk.host.customer_of(&run),
        Some((ann.id(), Requester::Program))
    );
    assert!(desk.host.warrant_of(&run).is_none(), "права больше нет");
}

/// Работа, которую служба заказала по прежней просьбе программы, тоже не хозяйская, хоть заказчика у неё и нет.
#[test]
fn a_continuation_of_a_programs_request_is_not_the_owners() {
    let desk = Desk::acting(Arc::new(Readers));
    let rights = vec![allow(Right::ReadProject), allow(Right::ReadContent)];
    let ann = desk.join("ann", rights);
    ann.act("collect", "words.collect", json!({})).unwrap();
    let run = desk.host.start_next_job(&["words.collect"]).unwrap();
    let warrant = desk.host.warrant_of(&run).unwrap();

    let order = JobOrder::new("words.collect", Priority::Background);
    let project = desk.host.project_turn();
    let next = desk
        .host
        .order_job_about(project, order, Some(&warrant))
        .unwrap();
    let next = desk.host.start_job(next.id()).unwrap();
    assert_eq!(
        desk.host.customer_of(&next),
        Some((ann.id(), Requester::Program))
    );
    // Работа самого редактора ни на чьём праве не держится и ничьей не зовётся.
    let own = desk
        .host
        .order_job_about(
            project,
            JobOrder::new("words.collect", Priority::Background),
            None,
        )
        .unwrap();
    let own = desk.host.start_job(own.id()).unwrap();
    assert_eq!(desk.host.customer_of(&own), None);
}

/// Действие, пока составляет которое заказ, успевают отобрать право и вернуть.
#[derive(Default)]
struct Slow(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl Actions for Slow {
    fn list(&self) -> Vec<Capability> {
        let read = vec![Right::ReadContent];
        vec![capability("words.collect", CapabilityKind::Job, read)]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        if let Some(meanwhile) = self.0.lock().unwrap().take() {
            meanwhile();
        }
        let order = JobOrder::new("words.collect", Priority::Background);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

/// Отзыв, пока службу ещё составляют: работа ещё не в очереди, но просьба уже принята, и возвращённое право её не оживляет.
#[test]
fn a_right_taken_while_the_work_is_composed_does_not_let_it_start() {
    let slow = Arc::new(Slow::default());
    let desk = Desk::acting(slow.clone());
    let rights = vec![allow(Right::ReadProject), allow(Right::ReadContent)];
    let ann = desk.join("ann", rights.clone());
    let host = desk.host.clone();
    let given = common::rights(rights);
    *slow.0.lock().unwrap() = Some(Box::new(move || {
        let connector = common::connector("ann");
        host.set_rights(&connector, common::rights(Vec::new()));
        host.set_rights(&connector, given);
    }));

    let refusal = ann.act("collect", "words.collect", json!({})).unwrap_err();
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert!(desk.host.start_next_job(&["words.collect"]).is_none());
    // Новая просьба идёт как обычно.
    ann.act("again", "words.collect", json!({})).unwrap();
    assert!(desk.host.start_next_job(&["words.collect"]).is_some());
}
