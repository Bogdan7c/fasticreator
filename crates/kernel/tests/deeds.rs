//! Действия и ресурсы, когда программа занята, проект сменили, а отданное освобождается своим кодом.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    code,
    cut::desk_with_cuts,
    desk::{Client, Desk, MAIN, capability, film, mark, opened, settings},
    picture,
    program::{Frames, frame},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

/// Программа, у которой прямо сейчас заняты руки.
#[derive(Default)]
struct Busy {
    is_busy: AtomicBool,
    done: AtomicU32,
    /// О каком проекте и о какой его работе просили в последний раз.
    about: Mutex<Option<Parting>>,
}

const EXPORT: &str = "export.start";

impl Actions for Busy {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::Export];
        vec![capability(EXPORT, CapabilityKind::Job, rights)]
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        assert_eq!(action, EXPORT);
        if self.is_busy.load(Ordering::SeqCst) {
            return Err(Refusal::new(RefusalCode::Busy).because("export.already_running"));
        }
        Ok(())
    }

    fn perform(&self, asked: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        *self.about.lock().unwrap() = Some(Parting::losing(asked.project, asked.work));
        let done = self.done.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Acted::Done(json!(done)))
    }
}

/// «Сейчас нельзя» клиент видит заранее, теми же словами, какими отказало бы само действие. Время прошло — та же просьба под
/// тем же ключом проходит.
#[test]
fn an_action_that_is_not_possible_now_says_so() {
    let program = Arc::new(Busy::default());
    let desk = Desk::acting(program.clone());
    let ann = desk.editor("ann");
    let available = || {
        let ask = Ask {
            place: Place::root(MAIN),
            operations: vec![EXPORT.to_owned()],
            objects: Vec::new(),
            at: None,
        };
        match ann.ask(Request::Availability(ask)) {
            ServerMessage::Availability { mut list, .. } => list.remove(EXPORT).unwrap(),
            other => panic!("ждали доступности: {other:?}"),
        }
    };
    assert_eq!(available(), Availability::Ready);
    program.is_busy.store(true, Ordering::SeqCst);
    let refusal = ann.act("night", EXPORT, json!({})).unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some("export.already_running"));
    assert_eq!(available(), Availability::Refused(refusal));
    program.is_busy.store(false, Ordering::SeqCst);
    assert_eq!(available(), Availability::Ready);
    assert_eq!(ann.act("night", EXPORT, json!({})), Ok(json!(1)));
    assert_eq!(ann.act("night", EXPORT, json!({})), Ok(json!(1)));
}

/// Решили сделать, глядя на прежний проект. В новом это было бы уже не то: сохранить поверх чужого файла, вывести другой фильм.
#[test]
fn an_action_decided_in_the_former_project_is_not_done_in_the_next() {
    let program = Arc::new(Busy::default());
    let desk = Desk::acting(program.clone());
    let ann = desk.editor("ann");
    let seen = ann.situation().event;
    desk.host.open(opened(film())).unwrap();
    let late = ann.act_seeing(seen, "night", EXPORT, json!({}));
    let replaced = reasons::PROJECT_REPLACED.to_owned();
    assert_eq!(code(late), (RefusalCode::Conflict, replaced));
    assert_eq!(program.done.load(Ordering::SeqCst), 0);
    let seen = ann.situation().event;
    ann.act_seeing(seen, "now", EXPORT, json!({})).unwrap();
}

/// Просьба пришла, а проект сменили или поправили, пока её рассматривали. Программа либо вовсе не берётся за неё, либо знает, о каком проекте и о
/// какой его работе просили: сама она спросить об этом уже опоздала.
#[test]
fn a_deed_knows_what_it_was_asked_about_whatever_happens_meanwhile() {
    type Meanwhile = fn(&Host, &Client);
    let edits: Meanwhile = |_, bob| drop(bob.send("late", vec![mark(1.0)]).unwrap());
    let opens: Meanwhile = |host, _| drop(host.open(opened(film())).unwrap());
    for (meanwhile, is_ever_refused) in [(edits, false), (opens, true)] {
        let (mut refused, mut done) = (0, 0);
        for entry in 2.. {
            let program = Arc::new(Busy::default());
            let actions = program.clone();
            let (desk, cut) = desk_with_cuts(film(), settings(), |own| Ports { actions, ..own });
            let ann = desk.editor("ann");
            let (seen, was) = (ann.situation().event, desk.host.parting_with_all());
            let (host, bob) = (desk.host.clone(), desk.editor("bob"));
            cut.before_entry(entry, move || meanwhile(&host, &bob));
            let answer = ann.act_seeing(seen, "night", EXPORT, json!({}));
            if !cut.has_happened() {
                break;
            }
            match *program.about.lock().unwrap() {
                Some(about) => {
                    done += 1;
                    assert_eq!(about, was, "перед входом {entry}");
                }
                None => {
                    refused += 1;
                    assert_eq!(code(answer).1, reasons::PROJECT_REPLACED);
                }
            }
        }
        assert_eq!(refused > 0, is_ever_refused);
        assert!(done > 0);
    }
}

/// Кадр рисовали по прежнему проекту, а пока рисовали, открыли другой. В новом его не отдают, и он освобождён.
#[test]
fn a_frame_of_the_former_project_is_not_lent() {
    let frames = Frames::default();
    let resources = Arc::new(frames.clone());
    let (desk, cut) = desk_with_cuts(film(), settings(), |own| Ports { resources, ..own });
    let ann = desk.editor("ann");
    let host = desk.host.clone();
    // Права сверили, место заняли, кадр нарисовали: осталось его отдать.
    cut.before_entry(4, move || {
        host.open(opened(film())).unwrap();
    });
    let answer = ann.ask(frame(16, Duration::from_secs(5)));
    assert!(cut.has_happened());
    let ServerMessage::Refused { refusal, .. } = answer else {
        panic!("кадр прежнего проекта отдан в новом: {answer:?}");
    };
    assert_eq!(refusal.reason.as_deref(), Some(reasons::PROJECT_REPLACED));
    assert_eq!((frames.given(), frames.held()), (1, 0));
    let again = ann.ask(frame(16, Duration::from_secs(5)));
    assert!(matches!(again, ServerMessage::Lease { .. }), "{again:?}");
}

static HOST: OnceLock<Host> = OnceLock::new();
static RETURNED: AtomicU32 = AtomicU32::new(0);

/// Ресурс, который при освобождении сам обращается к сессии. Порт это вправе: чужой код зовут вне замка.
struct Talkative;

impl Drop for Talkative {
    fn drop(&mut self) {
        assert!(!is_under_lock(), "чужой код зовут под замком");
        assert!(HOST.get().unwrap().revision() >= Revision(1));
        RETURNED.fetch_add(1, Ordering::SeqCst);
    }
}

struct Lends;

impl Resources for Lends {
    fn prepare<'a>(&'a self, Wanted { input, .. }: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let bytes = input["bytes"].as_u64().unwrap();
        let told = input["told"].as_u64().unwrap_or(bytes);
        Ok(Prepared::new(told, move |_| {
            Ok(Supply {
                offer: picture(bytes, Duration::from_secs(5)),
                resource: Arc::new(Talkative),
            })
        }))
    }
}

/// Ресурс, который падает, когда его отпускают.
struct Fragile;

impl Drop for Fragile {
    fn drop(&mut self) {
        panic!("упали, освобождая");
    }
}

struct LendsFragile;

impl Resources for LendsFragile {
    fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        Ok(Prepared::new(16, |_| {
            Ok(Supply {
                offer: picture(16, Duration::from_secs(5)),
                resource: Arc::new(Fragile),
            })
        }))
    }
}

/// Чужой код упал, освобождая своё. Ни сессия, ни тот, кто как раз в неё вошёл, этого не замечают.
#[test]
fn a_crash_while_freeing_costs_nothing() {
    let desk = Desk::on(film(), settings(), |own| Ports {
        resources: Arc::new(LendsFragile),
        ..own
    });
    let ann = desk.editor("ann");
    let lent = ann.ask(frame(16, Duration::from_secs(5)));
    assert!(matches!(lent, ServerMessage::Lease { .. }), "{lent:?}");
    desk.clock.pass(6);
    desk.host.tick();
    assert!(!desk.host.is_damaged());
    ann.send("after", vec![mark(0.5)]).unwrap();
}

/// Отданное в аренду возвращается любой дорогой — отказали, вернули сами, вышел срок, сменили проект, клиент ушёл, — и ни на
/// одной из них чужой код не работает под замком.
#[test]
fn what_was_lent_is_freed_outside_the_lock() {
    let desk = Desk::on(film(), settings(), |own| Ports {
        resources: Arc::new(Lends),
        ..own
    });
    assert!(HOST.set(desk.host.clone()).is_ok());
    let ann = desk.editor("ann");
    let returned = |count: u32, how: &str| {
        assert_eq!(RETURNED.swap(0, Ordering::SeqCst), count, "{how}");
    };
    let take = || match ann.ask(frame(16, Duration::from_secs(5))) {
        ServerMessage::Lease { lease, .. } => lease.id,
        other => panic!("ждали аренды: {other:?}"),
    };
    let too_large = ann.ask(frame(1 << 40, Duration::from_secs(5)));
    assert!(matches!(too_large, ServerMessage::Refused { .. }));
    returned(0, "места нет, и делать не начали");
    let larger_than_told = ann.ask(Request::Acquire {
        resource: "frame".to_owned(),
        input: json!({ "bytes": 17, "told": 16 }),
        place: Place::root(common::desk::MAIN),
    });
    let ServerMessage::Refused { refusal, .. } = larger_than_told else {
        panic!("отдали больше обещанного: {larger_than_told:?}");
    };
    assert_eq!(
        refusal.reason.as_deref(),
        Some(reasons::LEASE_LARGER_THAN_TOLD)
    );
    returned(1, "сделали больше обещанного");
    let resource = take();
    ann.ask(Request::Release { resource });
    returned(1, "вернул сам");
    take();
    desk.clock.pass(6);
    desk.host.tick();
    returned(1, "вышел срок");
    take();
    desk.host.open(opened(film())).unwrap();
    returned(1, "сменили проект");
    take();
    desk.session.disconnect(ann.link);
    returned(1, "ушёл");
    assert!(!desk.host.is_damaged());
}

/// Поручение, которое замечает, где его освобождают.
struct Baggage(Arc<AtomicU32>);

impl Drop for Baggage {
    fn drop(&mut self) {
        assert!(!is_under_lock(), "чужой код зовут под замком");
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

struct Sends(Arc<AtomicU32>);

impl Actions for Sends {
    fn list(&self) -> Vec<Capability> {
        vec![capability(EXPORT, CapabilityKind::Job, vec![Right::Export])]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        Ok(Acted::Ordered(Box::new(JobOrder {
            errand: Some(Errand::new(Baggage(Arc::clone(&self.0)))),
            ..JobOrder::new(EXPORT, Priority::Background)
        })))
    }
}

/// Поручение доходит до исполнителя один раз, а если работу отменили в очереди или в очередь не взяли, оно пропадает вместе с
/// ней — и освобождают его не под замком.
#[test]
fn what_a_job_carries_reaches_its_executor_or_is_freed_outside_the_lock() {
    let freed = Arc::<AtomicU32>::default();
    let mut settings = settings();
    settings.hub.jobs.waiting_per_connector = 1;
    let actions = Arc::new(Sends(Arc::clone(&freed)));
    let desk = Desk::with(film(), settings, actions);
    let ann = desk.editor("ann");
    let order = |key: &str| ann.act(key, EXPORT, json!({}));
    let first = order("first").unwrap()["job"].as_u64().unwrap();
    assert_eq!(code(order("second")).1, reasons::JOB_QUEUE_FULL);
    assert_eq!(freed.load(Ordering::SeqCst), 1, "в очередь не взяли");
    ann.act("cancel", "job.cancel", json!({ "job": first }))
        .unwrap();
    assert_eq!(freed.load(Ordering::SeqCst), 2, "отменили до начала");

    order("third").unwrap();
    let mut run = desk.host.start_next_job(&[EXPORT]).unwrap();
    let errand = run.take_errand().unwrap();
    assert!(run.take_errand().is_none(), "поручение одно");
    assert!(errand.clone().open::<u32>().is_none());
    assert!(errand.open::<Baggage>().is_some());
    assert_eq!(freed.load(Ordering::SeqCst), 3);
    let none = InputVersions::new();
    let settled = desk.host.finish_job(run, Outcome::Done(None), &none);
    assert_eq!(settled, Settled::Accepted);
    assert!(!desk.host.is_damaged());
}
