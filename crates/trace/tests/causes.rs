//! Граф причин: у кадра их несколько, одна работа нужна многим, а неизвестное не выдаётся за отсутствие.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, open_recorder};
use std::time::Duration;
use trace::{
    Causes, FrameId, FrameTrace, Id, JobId, Label, Level, OperationId, Phase, PlanId, PlanTrace,
    Record, RevisionId, SubmissionId, Subsystem, Value,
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
fn a_frame_and_a_job_may_be_causes_of_each_other() {
    let frame = FrameId::new(1);
    let job = JobId::new(2);
    // Кадр заказал работу, а потом опоздал из-за неё. Порядок записей ответа не меняет.
    for job_is_first in [true, false] {
        let recorder = open_recorder(1, 64);
        let writer = recorder.writer(&WORKER).unwrap();
        let ordered = || {
            let mut event = writer.event(&WORK);
            event.about(job).caused_by(frame).send().unwrap()
        };
        let late = || {
            let mut event = writer.event(&STAGE);
            event.about(frame).caused_by(job).send().unwrap()
        };
        let (ordered, late) = if job_is_first {
            let ordered = ordered();
            (ordered, late())
        } else {
            let late = late();
            (ordered(), late)
        };
        let graph = recorder.last(Duration::from_secs(5)).causes();
        assert_eq!(graph.causes(frame), [job.into()]);
        assert_eq!(graph.causes(job), [frame.into()]);
        assert!(graph.origins(frame).contains(&job.into()));
        assert!(graph.consequences(job).contains(&frame.into()));
        assert_eq!(graph.events(frame), [late]);
        assert_eq!(graph.events(job), [ordered]);
    }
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
    let records: Vec<Record> = snapshot.records().collect();
    let [begin, end] = records[..] else {
        panic!("начало и конец: {records:?}");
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
fn numbers_of_a_span_keep_their_names_from_the_beginning_to_the_end() {
    static READ: Label = Label::new(Subsystem::Files, Level::Events, "test.read")
        .with_values(&["packets", "read", "waited"]);
    let recorder = open_recorder(1, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    // Заказано при старте, прочитано к концу.
    let mut read = writer.event(&READ).value(Value::count(3)).start();
    read.value(Value::bytes(4096));
    read.value(Value::duration(Duration::from_millis(2)));
    read.end();
    let records: Vec<Record> = recorder.last(Duration::from_secs(5)).records().collect();
    let named = |record: &Record| ["packets", "read", "waited"].map(|name| record.value(name));
    assert_eq!(named(&records[0]), [Some(Value::count(3)), None, None]);
    let waited = Value::duration(Duration::from_millis(2));
    assert_eq!(
        named(&records[1]),
        [None, Some(Value::bytes(4096)), Some(waited)]
    );

    // Мест четыре на весь отрезок: лишнее число не занимает чужого места, а отмечено.
    let mut full = writer.event(&READ);
    let mut full = full.value(Value::count(1)).value(Value::count(2)).start();
    for number in 3..=5 {
        full.value(Value::count(number));
    }
    full.end();
    let end = recorder
        .last(Duration::from_secs(5))
        .records()
        .last()
        .unwrap();
    assert!(end.is_truncated);
    let values: Vec<Value> = end.values().collect();
    assert_eq!(values, [Value::count(3), Value::count(4)]);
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
        .records()
        .map(|record| record.is_truncated)
        .collect();
    assert_eq!(truncated, [false, true, false]);
    assert_eq!(snapshot.causes().causes(FrameId::new(1)).len(), 6);
}

/// Номера приехали вместе с работой в чужой поток, и от кадра видно и операцию, и версию. Чего не знали, того в
/// записи нет, а чему не хватило места, о том запись говорит.
#[test]
fn numbers_travel_with_the_work_and_tie_its_records_together() {
    let recorder = open_recorder(2, 64);
    let writer = recorder.writer(&WORKER).unwrap();
    let edits = [1, 2].map(OperationId::new);
    let revision = RevisionId::new(9);
    let plan = PlanTrace::fresh()
        .caused_by(revision)
        .caused_by(edits[0])
        .caused_by(edits[1]);
    let frame = FrameTrace::ordered(Some(plan.plan));
    let mut planned = writer.event(&STAGE);
    planned.about(plan.plan).caused_by_all(&plan.causes).send();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let writer = recorder.writer(&WORKER).unwrap();
            writer
                .event(&WORK)
                .about(frame.frame)
                .caused_by(frame.plan)
                .caused_by(FrameTrace::UNKNOWN.work)
                .send();
        });
    });
    let snapshot = recorder.last(Duration::from_secs(5));
    let origins = snapshot.causes().origins(frame.frame.unwrap());
    for cause in [revision.into(), edits[0].into(), edits[1].into()] {
        assert!(origins.contains(&cause), "{cause:?}: {origins:?}");
    }
    assert!(snapshot.records().all(|record| !record.is_truncated));

    let crowd = (0..20).fold(Causes::UNKNOWN, |causes, number| {
        causes.with(OperationId::new(number))
    });
    writer.event(&STAGE).caused_by_all(&crowd).send();
    let last = recorder.last(Duration::from_secs(5)).records().last();
    assert!(last.unwrap().is_truncated);
}
