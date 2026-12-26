//! Граф причин: у кадра их несколько, одна работа нужна многим, а неизвестное не выдаётся за отсутствие.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, open_recorder};
use std::time::Duration;
use trace::{
    FrameId, Id, JobId, Label, Level, OperationId, Phase, PlanId, RevisionId, SubmissionId,
    Subsystem, Value,
};

static STAGE: Label = Label::new(Subsystem::Timeline, Level::Events, "test.stage");
static WORK: Label = Label::new(Subsystem::Jobs, Level::Events, "test.work").with_values(&["done"]);

#[test]
fn a_frame_grows_from_several_causes_and_shares_them_with_its_neighbours() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let [drag, slider] = [1, 2].map(OperationId::new);
    let revision = RevisionId::new(10);
    let plan = PlanId::new(20);
    let [decode, physics] = [30, 31].map(JobId::new);
    let [first, second] = [40, 41].map(FrameId::new);

    writer.event(&STAGE).about(revision).caused_by(drag).send();
    writer.event(&STAGE).about(plan).caused_by(revision).send();
    // Физику заказало другое действие, раньше.
    writer
        .event(&WORK)
        .about(physics)
        .caused_by(slider)
        .start()
        .end();
    let decoded = writer.event(&WORK).about(decode).caused_by(plan).send();
    writer
        .event(&STAGE)
        .about(first)
        .caused_by(plan)
        .caused_by(decoded)
        .caused_by(physics)
        .send();
    writer
        .event(&STAGE)
        .about(second)
        .caused_by(plan)
        .caused_by(decoded)
        .send();
    writer
        .event(&STAGE)
        .about(SubmissionId::new(50))
        .caused_by(first)
        .send();

    let graph = recorder.last(Duration::from_secs(5)).causes();
    assert_eq!(
        graph.causes(first),
        [plan.into(), decoded.unwrap().into(), physics.into()],
        "прямые причины по порядку"
    );
    let numbers = |ids: Vec<Id>| -> Vec<Id> {
        let is_event = |id: &Id| matches!(id, Id::Event(_));
        ids.into_iter().filter(|id| !is_event(id)).collect()
    };
    let of_submission = numbers(graph.origins(SubmissionId::new(50)));
    assert_eq!(of_submission[0], first.into(), "ближняя причина первой");
    for cause in [
        plan.into(),
        revision.into(),
        decode.into(),
        physics.into(),
        drag.into(),
        slider.into(),
    ] {
        assert_eq!(
            of_submission.iter().filter(|id| **id == cause).count(),
            1,
            "{cause:?}"
        );
    }
    // Второй кадр от физики не зависит.
    let of_second = numbers(graph.origins(second));
    assert!(of_second.contains(&drag.into()));
    assert!(!of_second.contains(&physics.into()) && !of_second.contains(&slider.into()));
    // В обратную сторону: что испортил бы неверный план.
    let from_plan = numbers(graph.consequences(plan));
    assert!(from_plan.contains(&first.into()) && from_plan.contains(&second.into()));
    assert!(!numbers(graph.consequences(slider)).contains(&second.into()));
}

#[test]
fn events_of_a_subject_are_not_passed_off_as_its_causes() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let frame = FrameId::new(1);
    let queued = writer
        .event(&STAGE)
        .about(frame)
        .caused_by(PlanId::new(2))
        .send()
        .unwrap();
    let drawn = writer
        .event(&STAGE)
        .about(frame)
        .caused_by(queued)
        .send()
        .unwrap();
    let graph = recorder.last(Duration::from_secs(5)).causes();
    assert_eq!(graph.causes(frame), [PlanId::new(2).into()]);
    assert_eq!(graph.events(frame), [queued, drawn]);
    assert!(graph.causes(drawn).contains(&queued.into()));
}

#[test]
fn a_cause_that_left_no_records_is_known_only_by_its_number() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let frame = FrameId::new(1);
    let silent = JobId::new(9);
    writer.event(&STAGE).about(frame).caused_by(silent).send();
    let graph = recorder.last(Duration::from_secs(5)).causes();
    assert_eq!(graph.origins(frame), [silent.into()]);
    assert!(
        graph.events(silent).is_empty(),
        "о самой работе журнал ничего не знает"
    );
    assert!(graph.causes(silent).is_empty());
}

#[test]
fn equal_numbers_of_different_kinds_do_not_mix() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    writer
        .event(&STAGE)
        .about(FrameId::new(5))
        .caused_by(JobId::new(5))
        .send();
    writer
        .event(&STAGE)
        .about(JobId::new(5))
        .caused_by(OperationId::new(5))
        .send();
    let graph = recorder.last(Duration::from_secs(5)).causes();
    assert_eq!(graph.causes(FrameId::new(5)), [JobId::new(5).into()]);
    assert_eq!(graph.causes(PlanId::new(5)), []);
}

#[test]
fn a_span_closes_even_if_recording_is_switched_off_and_names_its_beginning() {
    let recorder = open_recorder(2, 64);
    let waiting = {
        let writer = recorder.writer(&WORKER).unwrap();
        let mut span = writer
            .event(&WORK)
            .about(JobId::new(3))
            .caused_by(OperationId::new(4))
            .start();
        span.value(Value::count(12));
        let id = span.id().unwrap();
        // Записанный отрезок закрывается, даже если подсистему тем временем выключили.
        recorder.set_level(Subsystem::Jobs, Level::Off);
        assert_eq!(writer.event(&WORK).send(), None);
        span.end();
        id
    };
    let snapshot = recorder.last(Duration::from_secs(5));
    let [begin, end] = snapshot.records[..] else {
        panic!("начало и конец: {:?}", snapshot.records);
    };
    assert_eq!((begin.phase, end.phase), (Phase::Begin, Phase::End));
    assert_eq!((begin.id, end.opening()), (waiting, Some(waiting)));
    assert_eq!(end.value("done"), Some(Value::count(12)));
    assert!(
        end.is_about(JobId::new(3)),
        "конец находится по тому же номеру, что и начало"
    );
    assert_eq!(end.causes().count(), 0, "начало отрезка — не причина");
}

#[test]
fn a_record_that_does_not_fit_everything_says_so() {
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let with_causes = |count: u64| {
        let mut event = writer.event(&STAGE);
        event
            .about(FrameId::new(1))
            .caused_by_each((0..count).map(JobId::new))
            .send();
    };
    with_causes(5);
    with_causes(6);
    // Больше причин выражают второй записью о том же кадре.
    writer
        .event(&STAGE)
        .about(FrameId::new(1))
        .caused_by(JobId::new(5))
        .send();
    let snapshot = recorder.last(Duration::from_secs(5));
    let truncated: Vec<bool> = snapshot
        .records
        .iter()
        .map(|record| record.is_truncated)
        .collect();
    assert_eq!(truncated, [false, true, false]);
    assert_eq!(snapshot.causes().causes(FrameId::new(1)).len(), 6);
}
