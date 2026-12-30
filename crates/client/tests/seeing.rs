//! Что библиотека вправе считать увиденным программой. Каждая проверка останавливает разговор ровно в опасном месте.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{
    Client, Dial, Line, News, Return, Web,
    line::{Incoming, NotSent, Outgoing},
    protocol::*,
};
use common::*;
use document::model::{
    fixtures::{Fixture, FixtureId},
    project::Project,
};
use kernel::{Acted, Actions, Asked, Host, Opened};
use serde_json::json;
use std::{
    io,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

const SAVE: &str = "project.save";

/// Программа с одним действием: считает, сколько раз проект «записали».
struct Saves(Arc<AtomicUsize>);

impl Actions for Saves {
    fn list(&self) -> Vec<Capability> {
        vec![Capability {
            id: SAVE.to_owned(),
            kind: CapabilityKind::Action,
            summary: "Записывает проект.".to_owned(),
            input: json!({ "type": "object" }),
            output: json!({ "type": "null" }),
            rights: vec![Right::SaveProject],
            acts_on: ActsOn::Whole,
            history: HistoryEffect::None,
            can_cancel: false,
            refusals: Vec::new(),
        }]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Acted::Done(Value::Null))
    }
}

/// Стол, за которым коннектору `helper` можно смотреть и записывать.
fn table() -> (Bench, Arc<AtomicUsize>) {
    let saved = Arc::new(AtomicUsize::new(0));
    let mut bench = Bench::with(Setting {
        actions: Arc::new(Saves(Arc::clone(&saved))),
        ..Setting::default()
    });
    bench.connector("helper", allow(&[Right::ReadProject, Right::SaveProject]));
    (bench, saved)
}

fn open_another(host: &Host) {
    let film: Project = Fixture::load(FixtureId::ManyClips).into_project();
    host.open(Opened::new(film)).unwrap();
}

/// Связь, перед первой подпиской которой случается `then`.
struct BeforeSubscribing {
    outgoing: Box<dyn Outgoing>,
    then: Arc<dyn Fn() + Send + Sync>,
    is_due: Arc<AtomicBool>,
}

impl Outgoing for BeforeSubscribing {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        let is_subscription = matches!(
            message,
            ClientMessage::Request { request, .. } if matches!(**request, Request::Subscribe(_))
        );
        if is_subscription && self.is_due.swap(false, Ordering::SeqCst) {
            (self.then)();
        }
        self.outgoing.send(message)
    }

    fn set_largest_message(&mut self, bytes: u64) {
        self.outgoing.set_largest_message(bytes);
    }
}

/// Другой проект открывают ровно между приветствием и первой подпиской: программа слышала только о прежнем.
#[test]
fn a_switch_between_the_greeting_and_the_subscription_is_not_counted_as_seen() {
    let (bench, saved) = table();
    let web = bench.open_web();
    let host = bench.host.clone();
    let then: Arc<dyn Fn() + Send + Sync> = Arc::new(move || open_another(&host));
    let is_due = Arc::new(AtomicBool::new(true));
    let due = Arc::clone(&is_due);
    let dial = through(Web::at(web.address()), move |line| Line {
        outgoing: Box::new(BeforeSubscribing {
            outgoing: line.outgoing,
            then: Arc::clone(&then),
            is_due: Arc::clone(&due),
        }),
        ..line
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    assert!(!is_due.load(Ordering::SeqCst), "проект открыт до подписки");
    let greeted = helper.welcome().project;

    let refused = helper.act(SAVE, json!({})).unwrap_err();

    assert_eq!(refused.reason(), Some("project.replaced"));
    assert_eq!(saved.load(Ordering::SeqCst), 0, "чужой проект не записан");
    // Прочитав, что открыто, программа действует.
    assert_ne!(helper.situation().unwrap().project, greeted);
    helper.act(SAVE, json!({})).unwrap();
    assert_eq!(saved.load(Ordering::SeqCst), 1);
}

/// Связь, которая замечает разрыв о смене проекта.
struct NoticesAGap {
    incoming: Box<dyn Incoming>,
    has_passed: Arc<AtomicBool>,
}

impl Incoming for NoticesAGap {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        if matches!(message, Some(ServerMessage::Gap(_))) {
            self.has_passed.store(true, Ordering::SeqCst);
        }
        Ok(message)
    }
}

/// Программа не дочитала разрыв с большим номером, а ядро сменилось на новое, где счёт только начат. Старый номер в новом
/// ядре ничего не значит: ни принять чужое за увиденное, ни отказывать, пока новый счёт не дорастёт до старого.
#[test]
fn unread_news_of_a_former_kernel_never_reach_the_new_one() {
    let ((former, _), (next, saved)) = (table(), table());
    let (former_web, next_web) = (former.open_web(), next.open_web());
    let address: Arc<Mutex<SocketAddr>> = Arc::new(Mutex::new(former_web.address()));
    let has_passed = Arc::new(AtomicBool::new(false));
    let (dialled, passed) = (Arc::clone(&address), Arc::clone(&has_passed));
    let dial = move || {
        let line = Web::at(*dialled.lock().unwrap()).dial()?;
        Ok(Line {
            incoming: Box::new(NoticesAGap {
                incoming: line.incoming,
                has_passed: Arc::clone(&passed),
            }),
            ..line
        })
    };
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    for second in 0..20 {
        former.owner_marks(f64::from(second));
    }
    open_another(&former.host);
    wait("разрыв дошёл", || {
        has_passed.load(Ordering::SeqCst)
    });
    // Ответ идёт позже разрыва, поэтому к нему тот уже лежит в очереди. Проекту этот ответ никого не учит.
    helper.capabilities().unwrap();
    let former_run = helper.welcome().session;

    *address.lock().unwrap() = next_web.address();
    former.door.end_all();
    wait("связь с новым ядром", || {
        helper.welcome().session != former_run
    });

    let now = helper.welcome();
    let mut news = Vec::new();
    while let Some(one) = helper.next_news(Default::default()).unwrap() {
        news.push(one);
    }
    let [News::Back(Return::Anew), News::Gap(gap)] = news.as_slice() else {
        panic!("ждали новое место и честный разрыв: {news:?}");
    };
    assert_eq!(gap.resume_after, now.event);
    assert_eq!(gap.project.as_ref(), Some(&now.project));
    assert_eq!(gap.lost, None);
    helper.act(SAVE, json!({})).unwrap();
    assert_eq!(saved.load(Ordering::SeqCst), 1);
}
