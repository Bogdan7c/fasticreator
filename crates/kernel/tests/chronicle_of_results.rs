//! Журнал о правке, которую принесла работа: по номеру работы видно, какой версией она стала. Журнал в программе один, поэтому эта проверка
//! живёт отдельной программой.
#![allow(clippy::unwrap_used, clippy::panic)]
mod common;

use common::desk::{Desk, MAIN};
use document::{
    editor::{Batch, EditorCommand},
    model::{
        clip_style::StyleEdit,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        project::{Place as Spot, Project},
    },
};
use kernel::*;
use protocol::*;
use serde_json::Map;
use std::{num::NonZeroUsize, time::Duration};

const DIM: &str = "clip.dim";

/// Работу завело само ядро: заказчика у неё нет, и просьбы тоже. Но версия вышла из-за неё, и связывает их в журнале только её номер.
#[test]
fn a_version_names_the_job_it_came_from() {
    let records_per_thread = NonZeroUsize::new(256).unwrap();
    let recorder = trace::Recorder::new(trace::Limits {
        memory_bytes: trace::Limits::memory_for(2, records_per_thread),
        records_per_thread,
    })
    .unwrap();
    recorder.set_every_level(trace::Level::Events);
    trace::install(recorder).unwrap();

    let desk = Desk::new();
    let order = JobOrder {
        input: Some(JobInput {
            variant: MAIN,
            revision: desk.revision(),
        }),
        ..JobOrder::new(DIM, Priority::Background)
    };
    let job = desk.host.order_job(order).unwrap();
    let run = desk.host.start_next_job(&[DIM]).unwrap();
    let clip = desk.document().tracks()[0].clips()[0].id();
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, 40.0)];
    let command = EditorCommand::EditClipStyle { clip, edits };
    let finished = desk.host.finish_job_editing(
        run,
        &JobEdit {
            last_look: &|| Ok(()),
            kept: KeptInHistory::Step,
            place: Spot::MAIN,
            while_in_hand: WhileInHand::Waits,
            completes: None,
            told: &|_: &Project| Map::new(),
            inputs: &|_: &Project, _: &Knowledge| InputVersions::new(),
            commands: &|batch: &mut Batch| Ok(batch.take(command.clone()).map(drop)?),
        },
    );
    assert!(matches!(finished, Finished::Settled(Settled::Accepted)));

    let snapshot = trace::installed().unwrap().last(Duration::from_secs(60));
    let applied: Vec<_> = snapshot
        .records()
        .filter(|record| record.label.name() == "commands.applied")
        .collect();
    let [applied] = &applied[..] else {
        panic!("версия одна: {applied:?}");
    };
    assert!(applied.is_about(trace::RevisionId::new(desk.revision().0)));
    let causes: Vec<_> = applied.causes().collect();
    assert_eq!(causes, [trace::JobId::new(job.0).into()]);
}
