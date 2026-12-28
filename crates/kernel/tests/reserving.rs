//! Место под кадр и звук занимают раньше, чем начинают их делать, а начатое бросают, когда результата больше не ждут.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Client, Desk, MAIN, film, opened, settings};
use common::*;
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Дольше этого не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Мастер, который начинает и ждёт, пока его отпустят.
#[derive(Default)]
struct Slow {
    begun: AtomicUsize,
    state: Mutex<State>,
    moved: Condvar,
}

#[derive(Default)]
struct State {
    stops: Vec<Arc<AtomicBool>>,
    is_free: bool,
}

impl Slow {
    fn wait_until_begun(&self) -> Arc<AtomicBool> {
        let state = self.state.lock().unwrap();
        let waited = self
            .moved
            .wait_timeout_while(state, PATIENCE, |state| state.stops.is_empty());
        let (mut state, waited) = waited.unwrap();
        assert!(!waited.timed_out(), "делать так и не начали");
        state.stops.remove(0)
    }

    fn free(&self) {
        self.state.lock().unwrap().is_free = true;
        self.moved.notify_all();
    }
}

impl Resources for Slow {
    fn prepare<'a>(&'a self, wanted: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
        let bytes = wanted.input["bytes"].as_u64().unwrap();
        let is_slow = wanted.input["slow"] == true;
        Ok(Prepared::new(bytes, move |stop| {
            self.begun.fetch_add(1, Ordering::SeqCst);
            if is_slow {
                let mut state = self.state.lock().unwrap();
                state.stops.push(Arc::clone(stop));
                self.moved.notify_all();
                let waited = self
                    .moved
                    .wait_timeout_while(state, PATIENCE, |state| !state.is_free);
                assert!(!waited.unwrap().1.timed_out(), "никто не отпустил");
            }
            if stop.load(Ordering::SeqCst) {
                return Err(Refusal::new(RefusalCode::Unavailable));
            }
            Ok(Supply {
                offer: picture(bytes, Duration::from_secs(5)),
                resource: Arc::new(()),
            })
        }))
    }
}

fn desk(leases: impl FnOnce(&mut LeaseLimits)) -> (Desk, Arc<Slow>) {
    let slow = Arc::<Slow>::default();
    let resources = Arc::clone(&slow);
    let mut settings = settings();
    leases(&mut settings.hub.leases);
    let desk = Desk::on(film(), settings, |own| Ports { resources, ..own });
    (desk, slow)
}

fn asks(client: &Client, input: Value) -> Result<ResourceId, Refusal> {
    asks_in(client, MAIN, input)
}

fn asks_in(client: &Client, variant: VariantId, input: Value) -> Result<ResourceId, Refusal> {
    let request = Request::Acquire {
        resource: "frame".to_owned(),
        input,
        place: Place::root(variant),
    };
    match client.ask(request) {
        ServerMessage::Lease { lease, .. } => Ok(lease.id),
        ServerMessage::Refused { refusal, .. } => Err(refusal),
        other => panic!("ждали аренды: {other:?}"),
    }
}

/// Места нет — делать не начинают: ни у того, кто занял своё, ни у того, кому ничего не осталось от общего.
#[test]
fn without_room_nothing_is_made() {
    let (desk, slow) = desk(|leases| {
        leases.bytes_per_client = 100;
        leases.bytes_in_all = 150;
    });
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let first = asks(&ann, json!({ "bytes": 80 })).unwrap();
    let too_large = (RefusalCode::Busy, reasons::LEASE_TOO_LARGE.to_owned());
    assert_eq!(code(asks(&ann, json!({ "bytes": 21 }))), too_large);
    let taken = (RefusalCode::Busy, reasons::LEASE_ROOM_TAKEN.to_owned());
    assert_eq!(code(asks(&bob, json!({ "bytes": 71 }))), taken);
    assert_eq!(slow.begun.load(Ordering::SeqCst), 1);
    ann.ask(Request::Release { resource: first });
    assert!(asks(&bob, json!({ "bytes": 71 })).is_ok());
}

/// Место занято с того мига, как начали делать, а не с того, как отдали.
#[test]
fn what_is_being_made_already_takes_its_room() {
    let (desk, slow) = desk(|leases| leases.bytes_per_client = 100);
    let ann = desk.editor("ann");
    std::thread::scope(|scope| {
        let first = scope.spawn(|| asks(&ann, json!({ "bytes": 80, "slow": true })));
        let _stop = slow.wait_until_begun();
        let too_large = (RefusalCode::Busy, reasons::LEASE_TOO_LARGE.to_owned());
        assert_eq!(code(asks(&ann, json!({ "bytes": 21 }))), too_large);
        assert_eq!(slow.begun.load(Ordering::SeqCst), 1);
        slow.free();
        first.join().unwrap().unwrap();
    });
}

/// Клиент ушёл, лишился права или открыли другой проект — делать велят перестать, просивший узнаёт настоящую причину, а место
/// свободно.
#[test]
fn what_nobody_waits_for_is_told_to_stop() {
    type Interruption = fn(&Desk, &Client);
    let cases: [(Interruption, &str); 3] = [
        (
            |desk, ann| desk.session.disconnect(ann.link),
            reasons::CONNECTION_CLOSED,
        ),
        (
            |desk, _| {
                let rest = rights(vec![allow(Right::ReadProject)]);
                desk.host.set_rights(&connector("ann"), rest);
            },
            reasons::NOT_GRANTED,
        ),
        (
            |desk, _| drop(desk.host.open(opened(film())).unwrap()),
            reasons::PROJECT_REPLACED,
        ),
    ];
    for (interrupt, reason) in cases {
        let (desk, slow) = desk(|leases| leases.bytes_in_all = 100);
        let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| asks(&ann, json!({ "bytes": 80, "slow": true })));
            let stop = slow.wait_until_begun();
            assert!(!stop.load(Ordering::SeqCst));
            interrupt(&desk, &ann);
            assert!(stop.load(Ordering::SeqCst), "{reason}: делают дальше");
            slow.free();
            let refusal = asked.join().unwrap().unwrap_err();
            assert_eq!(refusal.reason.as_deref(), Some(reason));
        });
        assert!(asks(&bob, json!({ "bytes": 80 })).is_ok(), "{reason}");
    }
}

/// Ветку убрали, пока рисовали её кадр: рисовать велят перестать, а место свободно. Кадр главной при этом дорисовывают.
#[test]
fn a_frame_of_a_removed_variant_is_told_to_stop() {
    let (desk, slow) = desk(|leases| leases.bytes_in_all = 100);
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let made = ann.branch("bright");
    std::thread::scope(|scope| {
        let gone = scope.spawn(|| asks_in(&bob, made, json!({ "bytes": 60, "slow": true })));
        let gone_stop = slow.wait_until_begun();
        let kept = scope.spawn(|| asks(&bob, json!({ "bytes": 30, "slow": true })));
        let kept_stop = slow.wait_until_begun();
        ann.drop_branch("drop", made).unwrap();
        assert!(gone_stop.load(Ordering::SeqCst), "делают дальше");
        assert!(!kept_stop.load(Ordering::SeqCst), "чужую ветку не трогают");
        slow.free();
        let refusal = gone.join().unwrap().unwrap_err();
        assert_eq!(refusal.reason.as_deref(), Some(reasons::VARIANT_NOT_FOUND));
        kept.join().unwrap().unwrap();
    });
    assert!(asks(&ann, json!({ "bytes": 70 })).is_ok());
}

/// Ресурса не вышло: ни байты, ни согласие владельца «один раз» на него не потрачены.
#[test]
fn a_resource_that_was_not_made_costs_nothing() {
    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let capped = Scope {
        most_bytes: Some(100),
        ..Scope::default()
    };
    let grants = vec![
        Grant {
            scope: capped,
            ..allow(Right::ReadSound)
        },
        grant(Right::ReadFrames, Decision::Ask),
    ];
    let link = join_guest(&mut hub, "listener", grants, at(0));
    let sound = Need::new(Right::ReadSound);
    let reserved = hub.reserve(link, &sound, 100, at(0)).unwrap();
    let spent = (RefusalCode::Forbidden, reasons::BYTES_SPENT.to_owned());
    assert_eq!(code(hub.reserve(link, &sound, 1, at(0)).map(drop)), spent);
    hub.give_up(reserved, at(0));
    // Вышло меньше обещанного — на счёт легло столько, сколько отдали.
    let reserved = hub.reserve(link, &sound, 100, at(0)).unwrap();
    let less = picture(40, Duration::from_secs(5));
    hub.lend_reserved(link, reserved, less, at(0)).unwrap();
    assert!(hub.reserve(link, &sound, 61, at(0)).is_err());
    let rest = hub.reserve(link, &sound, 60, at(0)).unwrap();
    hub.give_up(rest, at(0));

    let frames = Need::new(Right::ReadFrames);
    let refusal = hub.reserve(link, &frames, 10, at(0)).unwrap_err();
    let question = QuestionId(refusal.details["question"].as_u64().unwrap());
    hub.answer(owner, question, Answer::Once, at(0)).unwrap();
    let reserved = hub.reserve(link, &frames, 10, at(0)).unwrap();
    hub.give_up(reserved, at(0));
    let reserved = hub.reserve(link, &frames, 10, at(0)).unwrap();
    let frame = picture(10, Duration::from_secs(5));
    hub.lend_reserved(link, reserved, frame, at(0)).unwrap();
    // Кадр отдан — согласие кончилось.
    let asked_again = hub.reserve(link, &frames, 10, at(0)).unwrap_err();
    assert_eq!(asked_again.code, RefusalCode::NeedsConfirmation);
}
