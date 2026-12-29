//! Журнал сессии о том, что версий не выпускает: действия вне документа, сохранение по просьбе и отказы своему коду. Журнал в
//! программе один, поэтому эта проверка живёт отдельной программой.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    desk::{Desk, capability, clips, fade},
    operation,
};
use document::{
    editor::{Batch, CommandError, HistoryOutcome, SaveTarget},
    model::project::Place as Spot,
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::{
    num::NonZeroUsize,
    sync::{Arc, OnceLock},
    time::{Duration, SystemTime},
};

/// Сохраняет проект для того, кто попросил.
#[derive(Default)]
struct Saves(OnceLock<Host>);

impl Actions for Saves {
    fn list(&self) -> Vec<Capability> {
        let rights = vec![Right::SaveProject];
        vec![capability("project.save", CapabilityKind::Action, rights)]
    }

    fn perform(&self, asked: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        let cause = Cause::operation(asked.client, asked.operation.clone());
        let host = self.0.get().unwrap();
        let begin = host.begin_save(SaveTarget::OwnFile, cause).unwrap();
        assert!(host.complete_save(begin.ticket, SystemTime::UNIX_EPOCH));
        Ok(Acted::Done(Value::Null))
    }
}

#[test]
fn the_journal_tells_who_did_what_outside_the_document() {
    let records_per_thread = NonZeroUsize::new(256).unwrap();
    let recorder = trace::Recorder::new(trace::Limits {
        memory_bytes: trace::Limits::memory_for(2, records_per_thread),
        records_per_thread,
    })
    .unwrap();
    recorder.set_every_level(trace::Level::Events);
    trace::install(recorder).unwrap();

    let saves = Arc::new(Saves::default());
    let desk = Desk::acting(saves.clone());
    assert!(saves.0.set(desk.host.clone()).is_ok());
    let (ann, bob) = (desk.editor("ann"), desk.editor("bob"));
    let owner = desk.owner();
    for client in [&ann, &bob, &owner] {
        client.listen(&[Topic::Clients, Topic::Document]);
    }
    let clips = clips(&desk.document());
    ann.act("save", "project.save", json!({})).unwrap();
    // Свой код отказался сам, а отмену остановила чужая правка поверх.
    let own = |_: &mut Batch| Err::<(), _>(CommandError::NoGesture);
    let package = Package::at(Spot::MAIN);
    desk.session
        .run(ann.link, &package, own)
        .expect_err("код отказался");
    ann.send("ann", vec![fade(&clips[0], 40.0)]).unwrap();
    bob.send("bob", vec![fade(&clips[0], 50.0)]).unwrap();
    let undone = desk.session.undo(ann.link).unwrap();
    assert!(matches!(undone, HistoryOutcome::Disputed(_)));

    // Событие о действии видят он сам и владелец, и оба — от чьего имени оно сделано.
    let acted = EventBody::Acted {
        action: "project.save".to_owned(),
        shelf: None,
        job: None,
    };
    let is_acted = |event: &&Arc<Event>| event.body == acted;
    for (client, count) in [(&ann, 1), (&owner, 1), (&bob, 0)] {
        let heard = client.hear();
        let deeds: Vec<_> = heard.events.iter().filter(is_acted).collect();
        assert_eq!(deeds.len(), count);
        for deed in deeds {
            assert_eq!(deed.client, Some(ann.id()));
            assert_eq!(deed.operation, Some(operation("save")));
        }
        let is_saved = |event: &&Arc<Event>| matches!(event.body, EventBody::Saved { .. });
        let saved = heard.events.iter().find(is_saved).unwrap();
        assert_eq!(saved.client, Some(ann.id()), "сохранил тот, кто просил");
        assert_eq!(saved.operation, Some(operation("save")));
    }

    let snapshot = trace::installed().unwrap().last(Duration::from_secs(60));
    let named = |name: &str| {
        let records = snapshot.records();
        let found = records.filter(|record| record.label.name() == name);
        found.collect::<Vec<_>>()
    };
    let save = operation_number(ann.id(), &operation("save"));
    let [acted] = named("commands.acted")[..] else {
        panic!("действие одно");
    };
    assert!(acted.is_about(save));
    let [saved] = named("project.saved")[..] else {
        panic!("записали один раз");
    };
    assert!(saved.causes().any(|cause| cause == save.into()));
    assert_eq!(named("clients.refused").len(), 2, "оба отказа своему коду");
}
