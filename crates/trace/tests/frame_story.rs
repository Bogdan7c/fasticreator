//! Главное, ради чего журнал нужен: по записям найти, из-за чего опоздал кадр.
//!
//! Потоки повторяют настоящий путь: окно принимает жест, декодер открывает материал, картинка собирает
//! кадр, карта его рисует. В одно звено внесена задержка, и найти её нужно только по журналу.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{open_recorder, records};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use trace::{
    ClockSample, DeviceClockSpec, FrameId, Id, JobId, Label, Level, OperationId, Phase, PlanId,
    Record, RevisionId, Snapshot, Span, SubmissionId, Subsystem, ThisThread, Window,
};

static WINDOW: Label = Label::thread(Subsystem::Interface, "story.window");
static DECODER: Label = Label::thread(Subsystem::Decoding, "story.decoder");
static PICTURE: Label = Label::thread(Subsystem::Playback, "story.picture");
static CARD_CLOCK: Label = Label::new(Subsystem::Card, Level::Telemetry, "story.card_clock");

static GESTURE: Label = Label::new(Subsystem::Commands, Level::Events, "story.gesture");
static APPLIED: Label = Label::new(Subsystem::Commands, Level::Events, "story.applied");
static PLANNED: Label = Label::new(Subsystem::Timeline, Level::Events, "story.planned");
static QUEUED: Label = Label::new(Subsystem::Jobs, Level::Telemetry, "story.queued");
static DECODED: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "story.decode");
static COMPOSED: Label = Label::new(Subsystem::Playback, Level::Telemetry, "story.compose");
static DRAWN: Label = Label::new(Subsystem::Card, Level::Telemetry, "story.draw");
static LATE: Label = Label::new(Subsystem::Playback, Level::Events, "story.late");

const DELAY: Duration = Duration::from_millis(30);

/// Работа едет в другой поток вместе с отрезком ожидания: он закончится там, где её взяли.
struct DecodeJob {
    job: JobId,
    waiting: Span<ThisThread>,
}

/// Отрезок, у которого известны оба конца, на часах процессора.
struct Closed {
    label: &'static Label,
    subjects: Vec<Id>,
    from: i64,
    until: i64,
}

fn closed_spans(snapshot: &Snapshot) -> Vec<Closed> {
    let time = |record: &Record| {
        snapshot
            .on_processor(record.at)
            .unwrap()
            .moment
            .nanoseconds()
    };
    let ends = snapshot
        .records()
        .filter(|record| record.phase == Phase::End);
    ends.map(|end| {
        let is_beginning = |record: &Record| Some(record.id) == end.opening();
        let begin = snapshot.records().find(is_beginning).unwrap();
        Closed {
            label: end.label,
            subjects: begin.subjects().collect(),
            from: time(&begin),
            until: time(&end),
        }
    })
    .collect()
}

#[test]
fn the_journal_names_the_stage_that_made_the_frame_late() {
    trace::install(open_recorder(8, 256)).unwrap();
    let recorder = trace::installed().unwrap();
    let mut card = recorder
        .device_clock(DeviceClockSpec {
            name: &CARD_CLOCK,
            drift_parts_per_million: 50,
            samples_kept: records(16),
        })
        .unwrap();
    // Часы карты идут от своего нуля.
    let card_ahead = 77_000_000_000;
    let story_begins = Instant::now();
    let started = recorder.now();
    card.compare(ClockSample {
        device_nanoseconds: started.nanoseconds() + card_ahead,
        processor: started,
        error: Duration::from_micros(1),
    })
    .unwrap();

    let operation = OperationId::new(1);
    let (plan, frame) = (PlanId::new(3), FrameId::new(4));
    let [slow, quick] = [10, 11].map(JobId::new);
    let (order, orders) = mpsc::channel::<DecodeJob>();
    let (ready, frames) = mpsc::channel();
    let (composing, frame_is_begun) = mpsc::channel();
    let decoder = thread::spawn(move || {
        trace::name_thread(&DECODER);
        for DecodeJob { job, waiting } in orders {
            let decode = trace::event(&DECODED)
                .about(job)
                .caused_by(waiting.id())
                .start();
            waiting.end();
            if job == slow {
                // Дольше всего, что было до неё: на загруженной машине поток и сам ждёт своей очереди, и
                // тогда виновником честно оказалось бы ожидание.
                thread::sleep(DELAY + story_begins.elapsed());
            }
            // Сначала конец, потом готовность: иначе он может лечь уже за краем окна опоздавшего кадра.
            decode.end();
            ready.send(job).unwrap();
        }
    });
    let picture = thread::spawn(move || {
        trace::name_thread(&PICTURE);
        let compose = trace::event(&COMPOSED).about(frame).caused_by(plan).start();
        composing.send(()).unwrap();
        let first = frames.recv().unwrap();
        let second = frames.recv().unwrap();
        compose.end();
        let now = recorder.now().nanoseconds() + card_ahead;
        trace::event(&DRAWN)
            .about(SubmissionId::new(20))
            .caused_by(frame)
            .span(card.id().stamp(now), card.id().stamp(now + 1_500_000));
        trace::event(&LATE)
            .about(frame)
            .caused_by(first)
            .caused_by(second)
            .send()
    });
    trace::name_thread(&WINDOW);
    let gesture = trace::event(&GESTURE).about(operation).send();
    let revision = RevisionId::new(2);
    trace::event(&APPLIED)
        .about(revision)
        .caused_by(operation)
        .caused_by(gesture)
        .send();
    trace::event(&PLANNED)
        .about(plan)
        .caused_by(revision)
        .send();
    frame_is_begun.recv().unwrap();
    for job in [quick, slow] {
        let waiting = trace::event(&QUEUED).about(job).caused_by(plan).start();
        order.send(DecodeJob { job, waiting }).unwrap();
    }
    drop(order);
    let late = picture.join().unwrap().unwrap();
    decoder.join().unwrap();

    // Дальше — только журнал: опоздавший кадр даёт окно, окно — причины, причины — виновника.
    let all = recorder.last(Duration::from_secs(30));
    let trigger = all.records().find(|record| record.is(&LATE)).unwrap();
    assert_eq!(trigger.id, late);
    let window = Window {
        before: Duration::from_secs(10),
        after: Duration::from_millis(1),
    };
    let snapshot = recorder.snapshot(window.around(trigger.written));
    assert_eq!(snapshot.losses, []);
    let late_frame = trigger.subjects().next().unwrap();
    let origins = snapshot.causes().origins(late_frame);
    assert!(
        origins.contains(&operation.into()),
        "от кадра до жеста: {origins:?}"
    );

    let spans = closed_spans(&snapshot);
    let culprit = spans
        .iter()
        .filter(|span| {
            span.subjects
                .iter()
                .any(|subject| origins.contains(subject))
        })
        .max_by_key(|span| span.until - span.from)
        .unwrap();
    assert_eq!(
        (culprit.label, &culprit.subjects[..]),
        (&DECODED, &[slow.into()][..])
    );
    assert!(culprit.until - culprit.from >= DELAY.as_nanos() as i64);
    // Сборка кадра шла столько же, но она ждала: отрезки накладываются, а не складываются.
    let compose = spans.iter().find(|span| span.label == &COMPOSED).unwrap();
    assert!(compose.from <= culprit.until && culprit.from <= compose.until);
    // Рисование — на часах карты, а на общей шкале стоит после сборки.
    let draw = spans.iter().find(|span| span.label == &DRAWN).unwrap();
    assert_eq!(draw.until - draw.from, 1_500_000);
    assert!(
        draw.from >= compose.until - 1_000_000,
        "погрешность сверки учтена"
    );
    // Роли потоков дожили до чтения, хотя сами потоки уже закончились.
    let roles = snapshot.records().filter_map(|record| record.role);
    for role in [&WINDOW, &DECODER, &PICTURE] {
        assert!(roles.clone().any(|known| known == role), "{role:?}");
    }
}
