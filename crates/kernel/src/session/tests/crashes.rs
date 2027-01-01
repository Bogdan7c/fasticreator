//! Чужой код упал: порт программы, подготовка правки, расчёт службы. Документ цел, замок свободен, остальные работают.
use super::*;
use crate::{Acted, Asked, reasons};
use document::editor::{CommandError, EditorCommand, HistoryOutcome, SaveTarget};
use document::model::project::LinkPolicy;
use protocol::{
    Action, ActsOn, Capability, CapabilityKind, HistoryEffect, Refusal, RefusalCode, Value,
    VariantId,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::AtomicU32,
    time::SystemTime,
};

fn refusal(answer: ServerMessage) -> Refusal {
    match answer {
        ServerMessage::Refused { refusal, .. } => refusal,
        other => panic!("ждали отказа: {other:?}"),
    }
}

fn reason(refusal: &Refusal) -> &str {
    refusal.reason.as_deref().unwrap_or_default()
}

/// Пакет падает посреди подготовки. Правившему — отказ, а документ, история и соседи этого не заметили.
#[test]
fn a_crash_while_preparing_touches_nobody() {
    let table = Table::small();
    let guest = table.join("guest");
    let clips = table.clips();
    let before = (table.document(), table.host.revision());
    let done = table
        .session
        .run(table.window, &Package::default(), |batch| {
            let clip = batch.document()?.tracks()[0].clips()[0].id();
            batch.run(EditorCommand::SetClipsEnabled {
                clips: vec![clip],
                enabled: false,
                links: LinkPolicy::IgnoreLinks,
            })?;
            if batch.document()?.clip(clip).is_some() {
                panic!("расчёт упал");
            }
            Ok::<_, CommandError>(())
        });
    let Err(Refused::ByKernel(refusal)) = done else {
        panic!("ждали отказа ядра");
    };
    assert_eq!(reason(&refusal), reasons::CRASHED);
    assert_eq!((table.document(), table.host.revision()), before);
    assert!(!table.host.is_damaged());
    let answer = table.edit(guest, "next", vec![fade(&clips[0], 40.0)]);
    assert!(
        matches!(answer, ServerMessage::Receipt { .. }),
        "{answer:?}"
    );
}

/// Действия, которые падают: одно — посреди дела, другое — ещё когда спрашивают, чего ему надо.
#[derive(Default)]
struct Falls(AtomicU32);

impl Actions for Falls {
    fn list(&self) -> Vec<Capability> {
        ["fall.midway", "fall.at_once"]
            .map(|id| Capability {
                id: id.to_owned(),
                kind: CapabilityKind::Action,
                summary: "Падает.".to_owned(),
                input: json!({}),
                output: json!({}),
                rights: vec![Right::Export],
                rights_by_input: Vec::new(),
                acts_on: ActsOn::OneVariant,
                history: HistoryEffect::None,
                can_cancel: false,
                refusals: Vec::new(),
            })
            .to_vec()
    }

    fn access(&self, action: &str, _: &Value) -> Result<Vec<operations::Access>, Refusal> {
        assert_ne!(action, "fall.at_once", "упали сразу");
        Ok(Vec::new())
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("упали на полпути");
    }
}

/// Действие упало на полпути. Что из него успело выполниться, неизвестно, и повтор не делает его второй раз. А то, что упало
/// ещё до дела, можно просить снова.
#[test]
fn a_crashed_action_has_an_unknown_outcome() {
    let falls = Arc::new(Falls::default());
    let limits = HistoryLimits::default();
    let table = Table::new(FixtureId::MixedMedia, limits, falls.clone());
    let guest = table.join("guest");
    let act = |key: &str, name: &str| {
        let action = Action {
            operation: operation(key),
            seen: Some(EventNumber(0)),
            action: name.to_owned(),
            input: Value::Null,
        };
        refusal(table.ask(guest, Request::Act(action)))
    };
    for _ in 0..3 {
        let refusal = act("fall", "fall.midway");
        assert_eq!(refusal.code, RefusalCode::OutcomeUnknown);
        assert_eq!(reason(&refusal), reasons::ACTION_CRASHED);
    }
    assert_eq!(falls.0.load(Ordering::SeqCst), 1, "второй раз не звали");
    assert_eq!(reason(&act("at once", "fall.at_once")), reasons::CRASHED);
    let clips = table.clips();
    let answer = table.edit(guest, "next", vec![fade(&clips[0], 40.0)]);
    assert!(
        matches!(answer, ServerMessage::Receipt { .. }),
        "{answer:?}"
    );
}

/// Упало само ядро, под замком. Верить памяти о прошлом больше нельзя, но работа человека не пропала: документ читается и
/// сохраняется, а править снова можно, когда проект откроют заново.
#[test]
fn a_crash_under_the_lock_keeps_the_document() {
    let table = Table::small();
    let guest = table.join("guest");
    let clips = table.clips();
    table.edit(guest, "before", vec![fade(&clips[0], 40.0)]);
    let before = table.document();
    let crash = catch_unwind(AssertUnwindSafe(|| {
        table.session.within(|inside, _| {
            inside.is_tidying = true;
            panic!("упало само ядро");
        });
    }));
    assert!(crash.is_err());

    let refused = refusal(table.edit(guest, "after", vec![fade(&clips[0], 50.0)]));
    assert_eq!(reason(&refused), reasons::SESSION_DAMAGED);
    assert!(table.host.is_damaged());
    assert!(table.session.undo(table.window).is_err());
    assert_eq!(table.document(), before, "читать можно");
    let begin = table
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    assert_eq!(*begin.snapshot, before);
    assert!(
        table
            .host
            .complete_save(begin.ticket, SystemTime::UNIX_EPOCH)
    );

    table.host.open(Opened::new(before)).unwrap();
    assert!(!table.host.is_damaged());
    let answer = table.edit(guest, "again", vec![fade(&clips[0], 50.0)]);
    assert!(
        matches!(answer, ServerMessage::Receipt { .. }),
        "{answer:?}"
    );
    table.host.tick();
    let rest = table
        .session
        .within(|inside, _| inside.branches.main().editor.next_chore());
    assert!(rest.is_none(), "общие дела снова делают: {rest:?}");
}

/// Кадр не отдать: рендер упал. Клиент получает отказ, а аренды нет.
#[test]
fn a_crashed_supply_lends_nothing() {
    struct NoFrame;
    impl Resources for NoFrame {
        fn prepare<'a>(&'a self, _: &Wanted<'_>) -> Result<Prepared<'a>, Refusal> {
            Ok(Prepared::new(16, |_| panic!("рендер упал")))
        }
    }
    let limits = HistoryLimits::default();
    let table = Table::on(FixtureId::MixedMedia, limits, |ports| Ports {
        resources: Arc::new(NoFrame),
        ..ports
    });
    let guest = table.join("guest");
    let frame = Request::Acquire {
        resource: "frame".to_owned(),
        input: Value::Null,
        place: Place::root(VariantId::MAIN),
    };
    let refusal = refusal(table.ask(guest, frame));
    assert_eq!(reason(&refusal), reasons::CRASHED);
    let ServerMessage::Situation { situation, .. } = table.ask(guest, Request::Situation) else {
        panic!("сессия жива");
    };
    assert!(situation.leases.is_empty());
}

/// Список действий не собрать: программа падает. Язык правок от этого никуда не делся.
#[test]
fn a_crash_of_the_list_leaves_the_language() {
    struct NoList;
    impl Actions for NoList {
        fn list(&self) -> Vec<Capability> {
            panic!("списка нет");
        }
        fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
            unreachable!("звать нечего")
        }
    }
    let limits = HistoryLimits::default();
    let table = Table::new(FixtureId::MixedMedia, limits, Arc::new(NoList));
    let (known, _) = table.session.capabilities();
    assert!(known.iter().any(|own| own.id == "clip.delete"));
    assert!(matches!(
        table.session.undo(table.window),
        Ok(HistoryOutcome::NothingToDo)
    ));
}
