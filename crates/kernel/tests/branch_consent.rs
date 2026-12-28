//! Согласие владельца «один раз» — на одно дело с веткой. Его тратит то, о чём спросили, и ничто другое его не видит: ни вторая
//! копия закрытой ветки, ни список, ни сравнение.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, only},
    desk::{Client, Desk, MAIN, command, film, opened, settings, title},
    grant,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::time::Duration;

const SECRET: &str = "Hidden words";
const HALF_AN_HOUR: Duration = Duration::from_secs(30 * 60);

/// Ветка, тексты которой закрыты, пока не разрешит владелец, и коннектор, которому открыто всё остальное.
struct Closed {
    desk: Desk,
    title: String,
    secret: VariantId,
    guest: Client,
}

impl Closed {
    fn new() -> Self {
        let desk = Desk::on(film(), settings(), |ports| ports);
        let title = title(&desk);
        let window = desk.owner();
        let secret = window.branch("Secret name");
        let ask = Grant {
            scope: Scope {
                variants: vec![secret],
                ..Scope::default()
            },
            ..grant(Right::ReadContent, Decision::Ask)
        };
        // Решает первая подошедшая выдача.
        let rights = vec![
            ask,
            allow(Right::ReadProject),
            allow(Right::EditOwnVariant),
            allow(Right::Merge),
            allow(Right::ReadContent),
            allow(Right::ReadFrames),
            allow(Right::ReadSound),
        ];
        let guest = desk.join("guest", rights);
        let closed = Self {
            desk,
            title,
            secret,
            guest,
        };
        closed.write("first", SECRET);
        closed
    }

    /// Владелец пишет в закрытой ветке новое.
    fn write(&self, key: &str, text: &str) {
        let input = json!({ "clip": self.title, "text": text });
        let commands = vec![command("title.write", input)];
        let window = self.desk.owner();
        window.send_in(self.secret, key, commands).unwrap();
    }

    fn copy(&self, key: &str) -> Result<Variant, Refusal> {
        let input = json!({ "name": "copy", "parent": self.secret });
        self.guest.make_as(key, input)
    }

    /// Просьба дошла до владельца, и он ответил.
    fn answer<T: std::fmt::Debug>(&self, asked: Result<T, Refusal>, answer: Answer) {
        assert_eq!(asked.unwrap_err().code, RefusalCode::NeedsConfirmation);
        let (session, window) = (&self.desk.session, self.desk.window);
        let question = session.questions(window).unwrap()[0].clone();
        let about = (question.right, question.variant);
        assert_eq!(about, (Right::ReadContent, Some(self.secret)));
        session.answer(window, question.id, answer).unwrap();
    }

    /// Видны ли закрытые слова хоть в одном чтении, которое ни о чём не спрашивает.
    fn is_seen(&self) -> bool {
        let guest = &self.guest;
        let input = json!({ "object": self.title });
        let clip = guest.read_in(self.secret, "object.get", input);
        let read = [
            clip.unwrap().items.to_string(),
            serde_json::to_string(&guest.compare(self.secret)).unwrap(),
            serde_json::to_string(&guest.list()).unwrap(),
        ];
        read.iter()
            .any(|text| text.contains(SECRET) || text.contains("Secret name"))
    }
}

/// Одно согласие — одна копия. Иначе коннектор снимал бы их сколько угодно, вместе с тем, что владелец написал уже после.
#[test]
fn one_consent_is_one_copy_of_a_closed_branch() {
    let closed = Closed::new();
    closed.answer(closed.copy("copy"), Answer::Once);
    closed.copy("copy").unwrap();
    closed.write("later", "Written after the consent");
    let again = closed.copy("another copy").unwrap_err();
    assert_eq!(again.code, RefusalCode::NeedsConfirmation);
    assert_eq!(closed.guest.list().len(), 3);
}

/// То же при принятии: закрытое переезжает туда, где его видно, один раз.
#[test]
fn one_consent_carries_closed_work_once() {
    let closed = Closed::new();
    let work = everything_of(closed.secret);
    closed.answer(closed.guest.accept("take", &work), Answer::Once);
    // Примерка согласия не тратит.
    let trial = AcceptWork {
        mode: EditMode::DryRun,
        ..only(closed.secret, vec![common::branch::object(&closed.title)])
    };
    closed.guest.accept("trial", &trial).unwrap();
    closed.guest.accept("take", &work).unwrap();
    assert_eq!(closed.guest.revision_of(MAIN), closed.desk.revision());
    closed.write("later", "Written after the consent");
    let again = closed.guest.accept("take more", &work).unwrap_err();
    assert_eq!(again.code, RefusalCode::NeedsConfirmation);
}

/// Чтения, которые сами ни о чём не спрашивают, чужого согласия не замечают и не тратят. Разрешили на время — видят и они.
#[test]
fn a_consent_to_one_deed_does_not_open_the_readings() {
    let closed = Closed::new();
    assert!(!closed.is_seen());
    closed.answer(closed.copy("copy"), Answer::Once);
    assert!(!closed.is_seen());
    closed.copy("copy").unwrap();
    assert!(!closed.is_seen());
    let hour = Answer::For(Duration::from_secs(3600));
    closed.answer(closed.copy("another copy"), hour);
    assert!(closed.is_seen());
}

/// Согласие владельца — о ветке этого проекта. Открыли другой, а номера веток в нём те же: ни «один раз», ни «на полчаса», ни вопрос, на
/// который ещё не ответили, к нему не относятся.
#[test]
fn consent_does_not_reach_into_the_next_project() {
    for answer in [Some(Answer::Once), Some(Answer::For(HALF_AN_HOUR)), None] {
        let closed = Closed::new();
        let asked = closed.copy("copy");
        if let Some(answer) = answer {
            closed.answer(asked, answer);
        } else {
            assert_eq!(asked.unwrap_err().code, RefusalCode::NeedsConfirmation);
        }
        let (whole, _) = closed.desk.host.work();
        let next = Opened {
            variants: whole.variants,
            ..opened(whole.document)
        };
        closed.desk.host.open(next).unwrap();
        let (session, window) = (&closed.desk.session, closed.desk.window);
        assert_eq!(session.questions(window).unwrap(), [], "{answer:?}");
        assert!(!closed.is_seen(), "{answer:?}");
        let seen = closed.guest.situation().event;
        let input = json!({ "name": "copy", "parent": closed.secret });
        let again = closed.guest;
        let again = again.act_seeing(seen, "again", "variant.make", input);
        let again = again.unwrap_err();
        assert_eq!(again.code, RefusalCode::NeedsConfirmation, "{answer:?}");
        assert_eq!(session.questions(window).unwrap().len(), 1);
    }
}
