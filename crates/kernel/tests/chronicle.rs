//! Журнал сессии: по нему видно, какая просьба какого клиента сделала версию, что ему отказали и что проект сменили. Журнал в
//! программе один, поэтому эта проверка живёт отдельной программой.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::{
    desk::{Desk, clips, fade, film, opened, package},
    operation,
};
use document::editor::SaveTarget;
use kernel::*;
use protocol::*;
use std::{num::NonZeroUsize, time::Duration};

#[test]
fn the_journal_leads_from_a_version_to_its_request() {
    let records_per_thread = NonZeroUsize::new(256).unwrap();
    let recorder = trace::Recorder::new(trace::Limits {
        memory_bytes: trace::Limits::memory_for(2, records_per_thread),
        records_per_thread,
    })
    .unwrap();
    recorder.set_every_level(trace::Level::Events);
    trace::install(recorder).unwrap();

    let desk = Desk::new();
    let ann = desk.editor("ann");
    let clips = clips(&desk.document());
    let edit = package("fade", desk.revision(), vec![fade(&clips[0], 40.0)]);
    let made = ann.edit(edit.clone()).unwrap().revision;
    ann.edit(edit).unwrap();
    let undone = ann.undo("undo", made).unwrap().revision;
    ann.send("refused", vec![fade("clip:99999", 1.0)])
        .unwrap_err();
    ann.begin(1).unwrap();
    ann.show(1, 1, vec![fade(&clips[0], 30.0)]).unwrap();
    let dragged = ann.commit(1, 1, "drag").unwrap().revision;
    let begin = desk
        .host
        .begin_save(SaveTarget::OwnFile, Cause::kernel())
        .unwrap();
    desk.host
        .complete_save(begin.ticket, std::time::SystemTime::now());
    desk.host.open(opened(film())).unwrap();

    let snapshot = trace::installed().unwrap().last(Duration::from_secs(60));
    let named = |name: &str| {
        let records = snapshot.records();
        let found = records.filter(|record| record.label.name() == name);
        found.collect::<Vec<_>>()
    };
    let is_of = |record: &trace::Record, key: &str| {
        let number = operation_number(ann.id(), &operation(key));
        record.causes().any(|cause| cause == number.into())
    };
    let version = |revision: Revision| trace::RevisionId::new(revision.0);
    let applied = named("commands.applied");
    assert_eq!(applied.len(), 2, "повтор версии не выпускал");
    for (record, key, revision) in [(&applied[0], "fade", made), (&applied[1], "drag", dragged)] {
        assert!(
            record.is_about(version(revision)) && is_of(record, key),
            "{record:?}"
        );
    }
    let [back] = named("commands.undone")[..] else {
        panic!("отмена одна");
    };
    assert!(back.is_about(version(undone)) && is_of(&back, "undo"));
    let [repeated] = named("commands.repeated")[..] else {
        panic!("повтор один");
    };
    assert!(repeated.is_about(operation_number(ann.id(), &operation("fade"))));
    let refused = named("clients.refused");
    assert_eq!(refused.len(), 1);
    assert!(is_of(&refused[0], "refused"));
    let [saved] = named("project.saved")[..] else {
        panic!("записали один раз");
    };
    assert!(saved.is_about(version(dragged)));
    let [opened] = named("project.opened")[..] else {
        panic!("другой проект открыли один раз");
    };
    assert!(opened.is_about(version(desk.revision())));
}
