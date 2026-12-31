//! Цепочка от просьбы до показа: одна правка стала двумя кадрами, один из них показан, у соседней ветки всё своё.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Stand, on_disk, stand};
use recorder::{Chain, Kin, Levels, Query, Scope, Settings, Story};
use std::{num::NonZeroUsize, thread, time::Duration};
use trace::{
    ClockSample, DeviceClockSpec, FrameId, Id, JobId, Label, Level, OperationId, PlanId,
    RevisionId, Subsystem, VariantId,
};

static RECEIVED: Label = Label::new(Subsystem::Commands, Level::Events, "test.received");
static RELEASED: Label = Label::new(Subsystem::Commands, Level::Events, "test.released");
static PLAN: Label = Label::new(Subsystem::Playback, Level::Events, "test.plan");
static ORDERED: Label = Label::new(Subsystem::Playback, Level::Events, "test.ordered");
static WORK: Label = Label::new(Subsystem::Physics, Level::Telemetry, "test.work");
static PASS: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.pass");
static SHOWN: Label = Label::new(Subsystem::Card, Level::Events, "test.shown");
static CARD: Label = Label::thread(Subsystem::Card, "test.card");

const PAUSE: Duration = Duration::from_millis(5);
const ENOUGH: NonZeroUsize = NonZeroUsize::new(100).unwrap();

/// Операция 1 в ветке 10 стала версией 1, планом 5 и кадрами 100 и 101; операция 2 в ветке 20 — версией 2 и кадром 200.
fn tell(stand: &Stand) {
    let writer = stand.writer();
    let mut clock = stand
        .journal
        .device_clock(DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 50,
            samples_kept: NonZeroUsize::new(8).unwrap(),
        })
        .unwrap();
    for (number, variant) in [(1, 10), (2, 20)] {
        let request = OperationId::new(number);
        writer.event(&RECEIVED).about(request).send();
        writer
            .event(&RELEASED)
            .about(RevisionId::new(number))
            .about(VariantId::new(variant))
            .caused_by(OperationId::new(number))
            .send();
    }
    thread::sleep(PAUSE);
    let ordered = |frame: u64, why: Id| {
        let mut event = writer.event(&ORDERED);
        event.about(FrameId::new(frame)).caused_by(why).send();
    };
    writer
        .event(&PLAN)
        .about(PlanId::new(5))
        .caused_by(RevisionId::new(1))
        .send();
    ordered(100, PlanId::new(5).into());
    ordered(101, PlanId::new(5).into());
    ordered(200, RevisionId::new(2).into());
    let mut work = writer.event(&WORK);
    let work = work.about(JobId::new(7)).caused_by(PlanId::new(5)).start();
    thread::sleep(PAUSE);
    work.end();
    clock
        .compare(ClockSample {
            device_nanoseconds: 1_000_000,
            processor: stand.journal.now(),
            error: Duration::from_micros(3),
        })
        .unwrap();
    writer
        .event(&PASS)
        .about(FrameId::new(100))
        .caused_by(JobId::new(7))
        .at(clock.id().stamp(1_500_000))
        .send();
    thread::sleep(PAUSE);
    writer.event(&SHOWN).about(FrameId::new(100)).send();
    writer.event(&SHOWN).about(FrameId::new(100)).send();
}

fn told(change: impl FnOnce(&mut Settings)) -> (Stand, Story) {
    let mut settings = on_disk();
    settings.memory.levels = Levels::everywhere(Level::Telemetry);
    change(&mut settings);
    let stand = stand(settings);
    tell(&stand);
    let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    (stand, story)
}

fn kin_of(chain: &Chain<'_>, id: impl Into<Id>) -> Option<Kin> {
    let id = id.into();
    let mut links = chain.links.iter();
    links.find(|link| link.id.0 == id).map(|link| link.kin)
}

#[test]
fn a_request_leads_to_every_frame_it_made_and_to_the_one_that_was_shown() {
    let (_stand, story) = told(|_| {});
    let chain = story.chain(OperationId::new(1).into(), &[SHOWN.name()], ENOUGH);
    assert_eq!(kin_of(&chain, OperationId::new(1)), Some(Kin::Itself));
    for own in [FrameId::new(100), FrameId::new(101)] {
        assert_eq!(kin_of(&chain, own), Some(Kin::Consequence));
    }
    assert_eq!(kin_of(&chain, JobId::new(7)), Some(Kin::Consequence));
    assert_eq!(kin_of(&chain, FrameId::new(200)), None, "чужая правка");
    // Разветвление видно: из одного плана выросли два кадра и работа.
    let plan = chain.links.iter();
    let plan = plan.clone().find(|link| link.id.0 == PlanId::new(5).into());
    let plan = plan.unwrap();
    assert_eq!((plan.causes.len(), plan.effects.len()), (1, 3));
    // Показан один, и показан один раз — первый.
    let [shown] = &chain.arrivals[..] else {
        panic!("{:?}", chain.arrivals);
    };
    assert_eq!(shown.id.0, FrameId::new(100).into());
    assert!(shown.after_ns >= 3 * PAUSE.as_nanos() as i64, "{shown:?}");
    // Проход видеокарты лежит на её часах: погрешность дошла до ответа.
    assert!(chain.clock_error_ns >= 3000);
    let begins = chain.links.iter().filter_map(|link| link.lived);
    assert!(begins.map(|own| own.begins_ns).is_sorted());
    assert_eq!(chain.links_in_all, chain.links.len());
}

#[test]
fn from_the_frame_the_chain_leads_back_to_the_request_and_not_to_its_neighbours() {
    let (_stand, story) = told(|_| {});
    let chain = story.chain(FrameId::new(100).into(), &[SHOWN.name()], ENOUGH);
    assert_eq!(kin_of(&chain, OperationId::new(1)), Some(Kin::Origin));
    assert_eq!(kin_of(&chain, FrameId::new(100)), Some(Kin::Itself));
    assert_eq!(kin_of(&chain, FrameId::new(101)), None);
}

#[test]
fn a_chain_cut_short_says_so() {
    let (_stand, story) = told(|_| {});
    let whole = story.chain(OperationId::new(1).into(), &[], ENOUGH);
    assert!(whole.is_complete, "{whole:?}");
    let most = NonZeroUsize::new(2).unwrap();
    let cut = story.chain(OperationId::new(1).into(), &[], most);
    assert_eq!((cut.links.len(), cut.links_in_all), (2, whole.links.len()));
    assert!(!cut.is_complete);
    assert_eq!(kin_of(&cut, OperationId::new(1)), Some(Kin::Itself));
}

/// Без длительностей звено работы пропало, и цепочка не притворяется полной.
#[test]
fn a_chain_without_timings_names_who_was_silent() {
    let (_stand, story) = told(|settings| {
        settings.memory.levels = Levels::everywhere(Level::Events);
        settings.disk.enabled = false;
    });
    let chain = story.chain(OperationId::new(1).into(), &[SHOWN.name()], ENOUGH);
    assert_eq!(chain.arrivals.len(), 1);
    assert_eq!(kin_of(&chain, JobId::new(7)), None);
    let blind: Vec<_> = chain.blind.iter().map(|own| own.0).collect();
    assert!(blind.contains(&Subsystem::Physics), "{blind:?}");
    assert!(!chain.is_complete);
}

#[test]
fn a_branch_keeps_only_what_grew_from_its_versions() {
    let (_stand, story) = told(|_| {});
    let frames = |branch: u64, scope: Scope| -> Vec<Id> {
        let query = Query {
            branch: Some(VariantId::new(branch)),
            scope,
            names: vec![ORDERED.name().to_owned()],
            ..common::all_on_one_page()
        };
        let answer = story.answer(&query);
        let rows = answer.rows.iter();
        rows.flat_map(|row| row.entry.subjects()).collect()
    };
    let [first, second, other] = [100, 101, 200].map(|frame| Id::from(FrameId::new(frame)));
    assert_eq!(frames(10, Scope::Everything), [first, second]);
    assert_eq!(frames(20, Scope::Everything), [other]);
    // Условия складываются: кадр чужой ветки не подходит.
    assert_eq!(frames(20, Scope::About(first)), []);
    assert_eq!(frames(30, Scope::Everything), []);
}
