//! Рабочие ветки глазами чужой программы: завести, править, сравнить, принять, отменить — через настоящую дверь.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use client::{Client, Error, Line, Web, line::Incoming, protocol::*};
use common::*;
use serde_json::json;
use std::{
    io::{self, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Своя ветка без права на главную.
const TO_SUGGEST: [Right; 3] = [
    Right::ReadProject,
    Right::ReadContent,
    Right::EditOwnVariant,
];

const TO_MERGE: [Right; 4] = [
    Right::ReadProject,
    Right::ReadContent,
    Right::EditOwnVariant,
    Right::Merge,
];

fn wanted(name: &str) -> MakeVariant {
    MakeVariant {
        name: name.to_owned(),
        parent: VariantId::MAIN,
        at: None,
    }
}

fn mark_in(client: &Client, variant: VariantId, at: &str) -> Result<Receipt, Error> {
    let known = client.variants()?;
    let own = known.iter().find(|own| own.id == variant).unwrap();
    client
        .edit(Place::root(variant), own.revision)
        .command("marker.add", json!({ "at": at }))
        .send()
}

/// Версия, в которой эта программа видит ветку сейчас.
fn seen(by: &Client, variant: VariantId) -> Revision {
    let known = by.variants().unwrap().into_iter();
    let mut found = known.filter(|own| own.id == variant);
    found.next().expect("ветку видно").revision
}

/// Всё из ветки — в той версии, которую эта программа видит.
fn everything_of(by: &Client, from: VariantId) -> AcceptWork {
    AcceptWork {
        from,
        into: None,
        at: seen(by, from),
        choice: Choice::Everything,
        prevails: Vec::new(),
        into_at: None,
        mode: EditMode::Apply,
        label: None,
    }
}

fn refused(answer: Result<impl std::fmt::Debug, Error>) -> Refusal {
    match answer {
        Err(Error::Refused(refusal)) => *refusal,
        other => panic!("отказа нет: {other:?}"),
    }
}

/// Помощник предлагает в своей ветке, а главную тронуть не может. Принимает работу тот, кому это доверено.
#[test]
fn a_helper_suggests_and_another_accepts() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_SUGGEST));
    bench.connector("chief", allow(&TO_MERGE));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let chief = come_by_web(&web, "chief").unwrap();
    let before = bench.markers();

    let made = helper.make_variant(&wanted("Beat")).unwrap();
    assert_eq!(made.name.as_deref(), Some("Beat"));
    assert_eq!(helper.variants().unwrap().len(), 2);
    for at in ["2s", "4s"] {
        mark_in(&helper, made.id, at).unwrap();
    }
    assert_eq!(bench.markers(), before, "главная цела");
    let refusal = refused(mark_in(&helper, VariantId::MAIN, "6s"));
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    helper.choose_variant(made.id).unwrap();
    assert_eq!(helper.situation().unwrap().variant, made.id);

    let found = chief
        .compare_variants(made.id, &CompareVariants::default())
        .unwrap();
    assert_eq!(
        (found.theirs.variant, found.ours.variant),
        (made.id, VariantId::MAIN)
    );
    let found = found.differences;
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|one| one.side == Side::Theirs));
    let refusal = refused(helper.accept_work(&everything_of(&helper, made.id)));
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    let one = AcceptWork {
        choice: Choice::Only(vec![Pick::Object(found[0].unit.object.clone())]),
        ..everything_of(&chief, made.id)
    };
    assert_eq!(chief.accept_work(&one).unwrap().taken.len(), 1);
    assert_eq!(bench.markers(), before + 1);
    chief.accept_work(&everything_of(&chief, made.id)).unwrap();
    assert_eq!(bench.markers(), before + 2);

    let renamed_at = seen(&helper, made.id);
    helper
        .rename_variant(made.id, "Old beat", renamed_at)
        .unwrap();
    let names = |client: &Client| -> Vec<_> {
        let known = client.variants().unwrap().into_iter();
        known.filter_map(|own| own.name).collect()
    };
    assert_eq!(names(&chief), ["Old beat"]);
    // Пока решали, в ветке прибавилось: по прежней версии её не убрать.
    let decided_at = seen(&chief, made.id);
    mark_in(&helper, made.id, "8s").unwrap();
    let refusal = refused(helper.remove_variant(made.id, decided_at));
    assert_eq!(refusal.reason.as_deref(), Some("variant.changed_since"));
    let now = seen(&helper, made.id);
    helper.remove_variant(made.id, now).unwrap();
    assert_eq!(names(&chief), <[String; 0]>::default());
}

/// Разошлись больше чем на страницу: приходят все перемены, и все — о тех версиях, которые назвал ответ.
#[test]
fn a_long_comparison_comes_whole() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_SUGGEST));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let made = helper.make_variant(&wanted("Beat")).unwrap().id;
    let many = 620;
    for second in 0..many {
        mark_in(&helper, made, &format!("{second}s")).unwrap();
    }
    bench.owner_marks(4.5);
    let how = CompareVariants {
        only: vec![Side::Theirs],
        ..Default::default()
    };
    let found = helper.compare_variants(made, &how).unwrap();
    assert_eq!(found.differences.len(), many);
    let revisions = helper
        .variants()
        .unwrap()
        .into_iter()
        .map(|own| own.revision);
    let revisions: Vec<_> = revisions.collect();
    assert_eq!([found.ours.revision, found.theirs.revision], *revisions);
}

/// Делает `then`, когда приходит первая страница, за которой есть ещё: между ней и следующей.
struct AfterFirstPage<Then> {
    incoming: Box<dyn Incoming>,
    then: Then,
    is_due: Arc<AtomicBool>,
}

impl<Then: Fn() + Send> Incoming for AfterFirstPage<Then> {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        let has_more =
            matches!(&message, Some(ServerMessage::Page { page, .. }) if page.next.is_some());
        if has_more && self.is_due.swap(false, Ordering::SeqCst) {
            (self.then)();
        }
        Ok(message)
    }
}

/// Между страницами сравнения другая программа приняла часть работы, и начало ветки сдвинулось. Продолжать прежний список нельзя,
/// и библиотека читает его заново: приходит всё, что осталось взять, и ничего дважды.
#[test]
fn a_comparison_moved_between_its_pages_is_read_again() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_SUGGEST));
    bench.connector("chief", allow(&TO_MERGE));
    let web = bench.open_web();
    let chief = come_by_web(&web, "chief").unwrap();
    let is_due = Arc::new(AtomicBool::new(false));
    let (taken, due) = (Arc::new(std::sync::Mutex::new(None)), Arc::clone(&is_due));
    let picks = Arc::clone(&taken);
    let dial = through(Web::at(web.address()), move |line| {
        let (chief, picks) = (chief.clone(), Arc::clone(&picks));
        let accept = move || {
            let work: AcceptWork = picks.lock().unwrap().clone().unwrap();
            assert_eq!(chief.accept_work(&work).unwrap().taken.len(), 1);
        };
        Line {
            incoming: Box::new(AfterFirstPage {
                incoming: line.incoming,
                then: accept,
                is_due: Arc::clone(&due),
            }),
            ..line
        }
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let made = helper.make_variant(&wanted("Beat")).unwrap().id;
    let many = 620;
    for second in 0..many {
        mark_in(&helper, made, &format!("{second}s")).unwrap();
    }
    let how = CompareVariants::default();
    let whole = helper.compare_variants(made, &how).unwrap().differences;
    assert_eq!(whole.len(), many);
    *taken.lock().unwrap() = Some(AcceptWork {
        choice: Choice::Only(vec![Pick::Object(whole[0].unit.object.clone())]),
        ..everything_of(&helper, made)
    });
    is_due.store(true, Ordering::SeqCst);
    let left = helper.compare_variants(made, &how).unwrap().differences;
    assert!(
        !is_due.load(Ordering::SeqCst),
        "работу приняли между страницами"
    );
    assert_eq!(left, whole[1..]);
}

/// Своё отменяют и после чужих правок, чужое программе не отменить.
#[test]
fn a_program_takes_back_its_own_work_only() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let web = bench.open_web();
    let helper = come_by_web(&web, "helper").unwrap();
    let before = bench.markers();
    mark(&helper, "2s").unwrap();
    bench.owner_marks(4.0);
    let past = helper.past_of(VariantId::MAIN).unwrap();
    let (newest, own) = (&past[0], &past[1]);
    assert!(own.is_yours && !newest.is_yours);
    assert!(own.made_at.is_some() && own.touched_in_all == 1);
    assert!(own.touched[0].object.to_string().starts_with("marker:"));
    let revert = |edit: &PastEdit| RevertWork {
        variant: VariantId::MAIN,
        edit: edit.revision,
        reach: Reach::ThisEdit,
        mode: EditMode::Apply,
    };
    let refusal = refused(helper.revert_work(&revert(newest)));
    assert_eq!(refusal.code, RefusalCode::Forbidden);
    assert_eq!(bench.markers(), before + 2);
    let done = helper.revert_work(&revert(own)).unwrap();
    assert_eq!(done.undone.first(), own.operation.as_ref());
    assert_eq!(bench.markers(), before + 1);
}

/// Связь, которая рвётся на ответе об исполненном: работа принята, а программа об этом не узнала.
struct LosesDone {
    incoming: Box<dyn Incoming>,
    is_due: Arc<AtomicBool>,
}

impl Incoming for LosesDone {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        let message = self.incoming.receive()?;
        let is_done = matches!(message, Some(ServerMessage::Done { .. }));
        if is_done && self.is_due.swap(false, Ordering::SeqCst) {
            return Err(ErrorKind::ConnectionReset.into());
        }
        Ok(message)
    }
}

/// Библиотека вернулась и повторила тем же ключом: работу приняли однажды, и ответ тот же.
#[test]
fn an_acceptance_cut_off_before_its_answer_is_applied_once() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_MERGE));
    let web = bench.open_web();
    let is_due = Arc::new(AtomicBool::new(false));
    let losing = Arc::clone(&is_due);
    let dial = through(Web::at(web.address()), move |line| Line {
        incoming: Box::new(LosesDone {
            incoming: line.incoming,
            is_due: Arc::clone(&losing),
        }),
        ..line
    });
    let helper = Client::connect(dial, entrance("helper"), settings("helper")).unwrap();
    let made = helper.make_variant(&wanted("Beat")).unwrap();
    mark_in(&helper, made.id, "2s").unwrap();
    let (before, version) = (bench.markers(), bench.host.revision());
    is_due.store(true, Ordering::SeqCst);
    let work = everything_of(&helper, made.id);
    let done = helper.accept_work(&work).unwrap();
    assert!(!is_due.load(Ordering::SeqCst), "ответ пропал");
    assert!(done.receipt.repeated);
    assert_eq!(bench.markers(), before + 1);
    assert_eq!(bench.host.revision().0, version.0 + 1);
}
