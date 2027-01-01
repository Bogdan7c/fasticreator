//! Что ядро даёт порту окна: действие знает свой проект, чтение — открыты ли клиенту тексты, а чего у программы нет, у того есть
//! причина.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    desk::{Desk, MAIN, capability, film, opened, settings},
    *,
};
use kernel::*;
use operations::Content;
use protocol::{window::WindowPart, *};
use serde_json::json;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

const POINT: &str = "window.point_at";
const STATE: &str = "window.state";

/// Проект видно только в этой ветке.
fn sees_variant(variant: u64) -> Grant {
    Grant {
        scope: Scope {
            variants: vec![VariantId(variant)],
            ..Scope::default()
        },
        ..allow(Right::ReadProject)
    }
}

fn window_changed(variant: u64, version: u64) -> EventBody {
    EventBody::WindowChanged {
        variant: VariantId(variant),
        version,
        changed: vec![WindowPart::Player],
        at: "1s".to_owned(),
        is_playing: true,
    }
}

/// Окно, которое есть или которого нет.
#[derive(Default)]
struct Window {
    is_absent: bool,
    /// Проект меняют, пока ядро выясняет, какие файлы понадобятся.
    changes_project: AtomicBool,
    host: OnceLock<Host>,
    asked: Mutex<Vec<ProjectTurn>>,
    content: Mutex<Vec<Content>>,
}

fn absent(name: &str) -> Option<Refusal> {
    let refusal = Refusal::new(RefusalCode::Unavailable).because(reasons::WINDOW_ABSENT);
    [POINT, STATE].contains(&name).then_some(refusal)
}

impl Actions for Window {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::ControlPlayback];
        let show = capability(POINT, CapabilityKind::Action, rights);
        (!self.is_absent).then_some(show).into_iter().collect()
    }

    fn why_absent(&self, action: &str) -> Option<Refusal> {
        absent(action)
    }

    fn access(&self, _: &str, _: &Value) -> Result<Vec<operations::Access>, Refusal> {
        assert!(!is_under_lock());
        if self.changes_project.swap(false, Ordering::SeqCst) {
            self.host.get().unwrap().open(opened(film()))?;
        }
        Ok(Vec::new())
    }

    fn perform(&self, asked: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.asked.lock().unwrap().push(asked.project);
        Ok(Acted::Done(Value::Null))
    }
}

impl Readings for Window {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::ReadProject];
        let state = Capability {
            rights_by_input: Vec::new(),
            acts_on: ActsOn::Whole,
            ..capability(STATE, CapabilityKind::Query, rights)
        };
        (!self.is_absent).then_some(state).into_iter().collect()
    }

    fn why_absent(&self, query: &str) -> Option<Refusal> {
        absent(query)
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        self.content.lock().unwrap().push(asked.content);
        Ok(Reading {
            items: Value::Null,
            next: None,
        })
    }
}

fn desk(window: Window) -> (Desk, Arc<Window>) {
    let window = Arc::new(window);
    let port = Arc::clone(&window);
    let desk = Desk::on(film(), settings(), |own| Ports {
        actions: port.clone(),
        readings: port,
        ..own
    });
    assert!(window.host.set(desk.host.clone()).is_ok());
    (desk, window)
}

fn reason<T: std::fmt::Debug>(done: Result<T, Refusal>) -> String {
    let refusal = done.unwrap_err();
    refusal.reason.map(String::from).unwrap_or_default()
}

/// Пока разрешение проверяли, открыли другой проект: просили не о нём, и до программы просьба не доходит.
#[test]
fn an_action_allowed_in_one_project_is_not_done_in_another() {
    let (desk, window) = desk(Window::default());
    let ann = desk.editor("ann");
    ann.listen(&[Topic::Document]);
    ann.act("one", POINT, json!({})).unwrap();
    window.changes_project.store(true, Ordering::SeqCst);
    let done = ann.act("two", POINT, json!({}));
    assert_eq!(reason(done), reasons::PROJECT_REPLACED);
    // Узнала о новом проекте — просит уже о нём.
    let seen = ann.hear().told_up_to;
    ann.act_seeing(seen, "three", POINT, json!({})).unwrap();
    let asked = window.asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "просьба о прежнем проекте исполнена");
    assert_ne!(asked[0], asked[1], "проекты не отличить");
}

/// Программа узнаёт, открыты ли клиенту тексты: права на них у каждого свои.
#[test]
fn a_reading_knows_whether_texts_are_open() {
    let (desk, window) = desk(Window::default());
    let reads = vec![allow(Right::ReadProject)];
    let blind = desk.join("blind", reads.clone());
    let reader = [reads, vec![allow(Right::ReadContent)]].concat();
    let reader = desk.join("reader", reader);
    blind.read(STATE, json!({})).unwrap();
    reader.read(STATE, json!({})).unwrap();
    desk.owner().read(STATE, json!({})).unwrap();
    let content = window.content.lock().unwrap();
    assert_eq!(*content, [Content::Hidden, Content::Shown, Content::Shown]);
}

/// «Окна у этой программы нет» и «такого имени не бывает» — разные ответы: и на просьбу, и на чтение, и на вопрос, можно ли.
#[test]
fn what_the_program_lacks_has_a_reason() {
    let (desk, window) = desk(Window {
        is_absent: true,
        ..Window::default()
    });
    let ann = desk.editor("ann");
    let shown = ann.act("one", POINT, json!({}));
    assert_eq!(reason(shown), reasons::WINDOW_ABSENT);
    assert_eq!(reason(ann.read(STATE, json!({}))), reasons::WINDOW_ABSENT);
    let unknown = ann.act("two", "window.dance", json!({}));
    assert_ne!(reason(unknown), reasons::WINDOW_ABSENT);
    let names = [POINT, STATE, "window.dance"];
    let ask = Ask {
        place: Place::root(MAIN),
        operations: names.map(str::to_owned).to_vec(),
        objects: Vec::new(),
        at: None,
    };
    let ServerMessage::Availability { list, .. } = ann.ask(Request::Availability(ask)) else {
        panic!("ждали доступности");
    };
    let said = |name| match &list[name] {
        Availability::Refused(refusal) => refusal.reason.as_deref(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(said(POINT), Some(reasons::WINDOW_ABSENT));
    assert_eq!(said(STATE), Some(reasons::WINDOW_ABSENT));
    assert_eq!(said("window.dance"), None);
    assert!(window.asked.lock().unwrap().is_empty());
}

/// Окно открыто на ветке, которой клиенту не видно: новостей о нём он не слышит.
#[test]
fn news_of_the_window_follow_its_variant() {
    let (desk, _) = desk(Window::default());
    let told = |variant, version| {
        let news = News::new(Cause::kernel(), window_changed(variant, version));
        desk.host.publish(news);
    };
    let branch = desk.join("branch", vec![sees_variant(2)]);
    let all = desk.join("all", vec![allow(Right::ReadProject)]);
    for client in [&branch, &all] {
        client.listen(&[Topic::Playback]);
    }
    told(1, 1);
    told(2, 2);
    let versions = |news: Vec<EventBody>| -> Vec<u64> {
        let versions = news.iter().filter_map(|body| match body {
            EventBody::WindowChanged { version, .. } => Some(*version),
            _ => None,
        });
        versions.collect()
    };
    assert_eq!(versions(branch.news()), [2]);
    assert_eq!(versions(all.news()), [1, 2]);
}

/// Клиент не читает: прежнее об окне уступает место, о выброшенном сказано числом, а нынешнее остаётся и разрывом не считается.
#[test]
fn a_slow_reader_still_learns_the_latest() {
    let mut hub = hub();
    let link = join_guest(&mut hub, "slow", vec![allow(Right::ReadProject)], at(0));
    listen(&mut hub, link, &[Topic::Playback], at(0));
    let last = 1_000;
    for version in 1..=last {
        hub.publish(from_kernel(window_changed(1, version)), at(0));
    }
    let batch = hear(&mut hub, link, at(0));
    assert!(batch.thinned > 0, "очередь не переполнилась");
    assert_eq!(batch.gap, None, "мимолётное сочли нужным");
    let newest = batch.events.last().map(|event| &event.body);
    assert_eq!(newest, Some(&window_changed(1, last)));
}
