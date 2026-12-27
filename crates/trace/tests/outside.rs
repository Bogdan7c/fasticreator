//! Что журнал даёт тем, кто хранит записи вне его: постоянные номера, места чисел, сверки часов и
//! докуда помнит память.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{STEP, WORKER, open_recorder, write_steps};
use std::{num::NonZeroUsize, time::Duration};
use trace::{
    ClockId, ClockSample, DeviceClockSpec, EventId, FrameId, Id, JobId, Label, Level, OperationId,
    Phase, PlanId, RevisionId, SubmissionId, Subsystem, Value, VariantId,
};

static WAIT: Label = Label::new(Subsystem::Jobs, Level::Events, "test.outside_wait")
    .with_values(&["asked", "waited"]);

/// Эти байты лежат в файлах журнала: поменять их — перестать читать старые записи.
#[test]
fn codes_and_names_of_numbers_never_change() {
    let kept: [(Id, u8, &str); 8] = [
        (OperationId::new(9).into(), 1, "operation:9"),
        (RevisionId::new(9).into(), 2, "revision:9"),
        (PlanId::new(9).into(), 3, "plan:9"),
        (FrameId::new(9).into(), 4, "frame:9"),
        (JobId::new(9).into(), 5, "job:9"),
        (SubmissionId::new(9).into(), 6, "submission:9"),
        (EventId::new(9).into(), 7, "event:9"),
        (VariantId::new(9).into(), 8, "variant:9"),
    ];
    for (id, code, text) in kept {
        assert_eq!(id.coded(), (code, 9));
        assert_eq!(Id::decoded(code, 9), Some(id));
        assert_eq!(id.to_string(), text);
        assert_eq!(text.parse(), Ok(id));
    }
    assert_eq!(Id::decoded(0, 9), None);
    for wrong in ["frame", "frame:", "frame:-1", "unknown:1", ""] {
        assert!(wrong.parse::<Id>().is_err(), "{wrong}");
    }
}

#[test]
fn numbers_of_a_span_end_keep_their_places() {
    let recorder = open_recorder(1, 8);
    let writer = recorder.writer(&WORKER).unwrap();
    let mut wait = writer.event(&WAIT).value(Value::count(3)).start();
    wait.value(Value::bytes(7));
    wait.end();
    let snapshot = recorder.last(Duration::from_secs(5));
    let end = snapshot.records().last().unwrap();
    assert_eq!(end.phase, Phase::End);
    let placed: Vec<_> = end.placed_values().collect();
    assert_eq!(placed, [(1, Value::bytes(7))]);
}

#[test]
fn memory_says_since_when_it_remembers_everything() {
    let recorder = open_recorder(2, 4);
    let [busy, quiet] = [(); 2].map(|()| recorder.writer(&WORKER).unwrap());
    write_steps(&quiet, 0..2);
    write_steps(&busy, 0..4);
    assert_eq!(recorder.whole_since(), None, "ещё ничего не вытеснено");
    write_steps(&busy, 4..10);
    let since = recorder.whole_since().unwrap();
    let snapshot = recorder.last(Duration::from_secs(5));
    let oldest_of_busy = snapshot
        .records()
        .find(|record| record.thread == busy.thread() && record.is(&STEP))
        .unwrap();
    assert_eq!(since, oldest_of_busy.written);
}

#[test]
fn a_copy_of_the_samples_converts_time_like_the_journal_itself() {
    let recorder = open_recorder(1, 4);
    let mut clock = recorder
        .device_clock(DeviceClockSpec {
            name: &WORKER,
            drift_parts_per_million: 100,
            samples_kept: NonZeroUsize::new(4).unwrap(),
        })
        .unwrap();
    for step in 0..3 {
        clock
            .compare(ClockSample {
                device_nanoseconds: step * 1_000_000,
                processor: recorder.now() + Duration::from_millis(step as u64),
                error: Duration::from_micros(500),
            })
            .unwrap();
    }
    let book = recorder.clock_book();
    let (id, history) = book.histories().next().unwrap();
    assert_eq!(id, clock.id());
    assert_eq!(
        ClockId::from_code(ClockId::Device(id).code()),
        ClockId::Device(id)
    );
    let copied = history.samples.clone();
    let comparisons = trace::Comparisons {
        drift_parts_per_million: history.drift_parts_per_million,
        samples: &copied,
    };
    assert_eq!(
        comparisons.on_processor(1_500_000),
        book.on_processor(id.stamp(1_500_000))
    );
}
