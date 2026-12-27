//! Журнал: по нему видно, какая операция завела работу и чем та кончилась. Общий журнал в программе один,
//! поэтому эта проверка живёт отдельной программой.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::{num::NonZeroUsize, time::Duration};

#[test]
fn the_journal_leads_from_a_lost_job_to_its_request() {
    let records_per_thread = NonZeroUsize::new(256).unwrap();
    let recorder = trace::Recorder::new(trace::Limits {
        memory_bytes: trace::Limits::memory_for(2, records_per_thread),
        records_per_thread,
    })
    .unwrap();
    recorder.set_every_level(trace::Level::Telemetry);
    trace::install(recorder).unwrap();

    let mut hub = hub();
    let owner = join_owner(&mut hub, at(0));
    let link = join_guest(&mut hub, "maker", vec![allow(Right::Export)], at(0));
    let request = operation("export-7");
    let mut order = JobOrder::new("export.video", Priority::Background);
    order.operation = Some(request.clone());
    let need = Need::new(Right::Export);
    let job = hub.order_job(link, &need, order, at(0)).unwrap();
    let run = hub.start_next_job(&["export.video"], at(1)).unwrap();
    hub.set_rights(owner, &connector("maker"), Rights::default(), at(2))
        .unwrap();
    let settled = hub.finish_job(run, Outcome::Done(None), &InputVersions::new(), at(4));
    assert_eq!(settled, Settled::Stopped);
    let again = need.clone().for_operation(request.clone());
    hub.authorize(link, &again, at(5)).unwrap_err();

    let snapshot = trace::installed().unwrap().last(Duration::from_secs(60));
    let named = |name: &str| {
        let records = snapshot.records();
        let found: Vec<_> = records
            .filter(|record| record.label.name() == name)
            .collect();
        found
    };
    let whole = |record: &trace::Record, name: &str| match record.value(name).unwrap().number {
        trace::Number::Whole(number) => number,
        trace::Number::Real(_) => panic!("здесь только целые"),
    };
    let about = trace::JobId::new(job.0);
    let steps: Vec<i64> = named("jobs.changed")
        .iter()
        .filter(|record| record.is_about(about))
        .map(|record| whole(record, "state"))
        .collect();
    assert_eq!(steps, [1, 2, 4], "в очереди, идёт, останавливается");
    let over = named("jobs.over");
    assert_eq!(over.len(), 1);
    assert_eq!(
        (whole(&over[0], "state"), whole(&over[0], "ran_ms")),
        (7, 3000)
    );
    assert_eq!(named("jobs.result_dropped").len(), 1);
    assert_eq!(named("clients.rights_changed").len(), 1);
    assert_eq!(named("clients.refused").len(), 1);

    let origins = snapshot.causes().origins(about);
    let number = operation_number(link.client(), &request);
    assert!(origins.contains(&number.into()));
    assert_ne!(number, operation_number(owner.client(), &request));
}
