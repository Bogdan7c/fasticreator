//! Согласие владельца «один раз» — на одно дело с веткой. Его тратит то, о чём спросили, и ничто другое его не видит: ни вторая
//! копия закрытой ветки, ни список, ни сравнение.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    allow,
    branch::{everything_of, only},
    desk::{Client, Desk, MAIN, command, film, mark, opened, settings, title},
    grant,
};
use document::{
    editor::{DocumentOrigin, SaveTarget},
    model::identity::{ProjectId as Identity, ProjectIdentity},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::time::{Duration, SystemTime};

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
        // Проект ветки не назван, как в прежних записях: вопрос задают в любом.
        let who = common::connector("guest");
        desk.host.load_rights(&who, common::rights(rights)).unwrap();
        let guest = desk.come("guest");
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

/// Личности двух проектов.
const FILM: u128 = 71;
const OTHER_FILM: u128 = 72;

/// Проект, который однажды сохранили: личность у него та же, сколько бы раз его ни открыли.
fn saved_as(number: u128, whole: Whole) -> Opened {
    let identity = ProjectIdentity::new(Identity::from_random(number));
    Opened {
        document: whole.document,
        origin: DocumentOrigin::File {
            written_at: None,
            identity: Some(identity),
        },
        variants: whole.variants,
    }
}

/// Разрешение читать содержимое в одной этой ветке.
fn reads_in(variant: VariantId) -> Grant {
    Grant {
        scope: Scope {
            variants: vec![variant],
            ..Scope::default()
        },
        ..allow(Right::ReadContent)
    }
}

impl Closed {
    /// Видны ли гостю тексты главной.
    fn is_main_seen(&self) -> bool {
        let input = json!({ "object": self.title });
        let clip = self.guest.read_in(MAIN, "object.get", input).unwrap();
        !clip.items.to_string().contains("$hidden")
    }

    /// Владелец выдаёт гостю право на закрытую ветку и на главную.
    fn is_given_the_branch(&self) {
        let rights = vec![
            reads_in(self.secret),
            reads_in(MAIN),
            Grant {
                right: Right::EditDirectly,
                ..reads_in(self.secret)
            },
            allow(Right::ReadProject),
            allow(Right::Merge),
        ];
        let (who, rights) = (common::connector("guest"), common::rights(rights));
        let window = self.desk.window;
        self.desk.session.set_rights(window, &who, rights).unwrap();
    }

    fn edit_the_branch(&self, key: &str) -> Result<Receipt, Refusal> {
        self.guest.send_in(self.secret, key, vec![mark(1.0)])
    }

    /// Какие ветки называют права, о которых гостю рассказали последними.
    fn told_branches(&self) -> Option<Vec<VariantId>> {
        let news = self.guest.news().into_iter().rev();
        let mut told = news.filter_map(|event| match event {
            EventBody::RightsChanged { grants, .. } => Some(grants),
            _ => None,
        });
        let named = told.next()?.into_iter();
        Some(named.flat_map(|grant| grant.scope.variants).collect())
    }
}

/// Право на одну ветку выдали в одном проекте. В другом под тем же номером чужая работа, и права там нет, а вернулись — снова есть. Право на
/// главную, она есть в каждом, и право без веток действуют везде.
#[test]
fn a_right_to_a_branch_stays_in_its_project() {
    let closed = Closed::new();
    let (whole, _) = closed.desk.host.work();
    let open = |number| {
        let next = saved_as(number, whole.clone());
        closed.desk.host.open(next).unwrap();
    };
    open(FILM);
    closed.guest.listen(&[Topic::Document]);
    closed.is_given_the_branch();
    let told = vec![closed.secret, MAIN, closed.secret];
    assert_eq!(closed.told_branches(), Some(told.clone()));
    closed.edit_the_branch("here").unwrap();
    assert!(closed.is_seen() && closed.is_main_seen());
    open(OTHER_FILM);
    assert!(!closed.is_seen(), "под этим номером чужая ветка");
    assert!(closed.is_main_seen());
    assert_eq!(closed.guest.list().len(), 2, "проект ему открыт");
    assert_eq!(closed.told_branches(), Some(vec![MAIN]));
    let edit = closed.edit_the_branch("there").unwrap_err();
    assert_eq!(edit.code, RefusalCode::Forbidden, "{edit:?}");
    assert_eq!(edit.reason.as_deref(), Some(reasons::OTHER_PROJECT));
    open(FILM);
    assert!(closed.is_seen() && closed.is_main_seen());
    assert_eq!(closed.told_branches(), Some(told.clone()));
}

/// Проект записали копией. Зовут его теперь иначе, а ветки в этой сессии те же самые, и права на них целы. Выданные заново — тоже.
#[test]
fn a_right_to_a_branch_survives_saving_a_copy() {
    let closed = Closed::new();
    let host = &closed.desk.host;
    host.open(saved_as(FILM, host.work().0)).unwrap();
    closed.is_given_the_branch();
    let before = closed.guest.situation().project;
    let begin = host.begin_save(SaveTarget::OtherFile, Cause::kernel());
    assert!(host.complete_save(begin.unwrap().ticket, SystemTime::UNIX_EPOCH));
    let project = closed.guest.situation().project;
    assert_ne!(project, before);
    assert!(closed.is_seen() && closed.is_main_seen());
    // Записывают новое право уже с новым именем: в следующий раз откроют этот файл.
    let signed = host.signed(vec![reads_in(closed.secret), reads_in(MAIN)]);
    assert_eq!(signed[0].scope.project.as_ref(), Some(&project));
    assert_eq!(signed[1], reads_in(MAIN));
    closed.is_given_the_branch();
    assert!(closed.is_seen());
}

/// Прежние записи проекта не называли. Чья это ветка, неизвестно, и открывает такая запись одну главную.
#[test]
fn a_right_that_names_no_project_opens_only_the_main_branch() {
    let closed = Closed::new();
    let old = r#"{"right":"read_content","decision":"allow","scope":{"variants":[1,2]}}"#;
    let old: Grant = serde_json::from_str(old).unwrap();
    assert!(old.scope.variants.contains(&closed.secret));
    let rights = common::rights(vec![old, allow(Right::ReadProject)]);
    let who = common::connector("guest");
    closed.desk.host.set_rights(&who, rights);
    assert!(!closed.is_seen() && closed.is_main_seen());
}

/// Гостю открыта одна ветка одного проекта. В другом он не слышит и того, что касается всех веток сразу: беды с файлом.
#[test]
fn a_right_from_another_project_hears_nothing_of_this_one() {
    let closed = Closed::new();
    let only = Grant {
        right: Right::ReadProject,
        ..reads_in(closed.secret)
    };
    let who = common::connector("guest");
    let (session, window) = (&closed.desk.session, closed.desk.window);
    let rights = common::rights(vec![only]);
    session.set_rights(window, &who, rights).unwrap();
    closed.guest.listen(&[Topic::Document]);
    let host = &closed.desk.host;
    let hears = |trouble| {
        host.tell_file_trouble(trouble);
        let news = closed.guest.news();
        let is_trouble = |body: &EventBody| matches!(body, EventBody::FileTrouble { .. });
        news.iter().any(is_trouble)
    };
    assert!(hears(Some(reasons::FILE_NOT_WRITTEN)));
    host.open(saved_as(OTHER_FILM, host.work().0)).unwrap();
    assert!(!hears(Some(reasons::FILE_NOT_WRITTEN)));
}
