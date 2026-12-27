//! Контрольная неисправность: четыре подставленные беды, и по одним записям находится верная причина.
//! Потом то же без подробностей — и рекордер признаёт, чего по таким записям не узнать.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{PATIENCE, Stand, on_disk, stand};
use recorder::{DiskState, Explanation, Levels, Settings, Story, SubsystemName};
use std::{sync::mpsc, thread, time::Duration};
use trace::{EventId, FrameId, JobId, Label, Level, OperationId, PlanId, Subsystem};

static SEEK: Label = Label::new(Subsystem::Commands, Level::Events, "test.seek");
static ORDERED: Label = Label::new(Subsystem::Playback, Level::Events, "test.frame_ordered");
static SHOWN: Label = Label::new(Subsystem::Playback, Level::Events, "test.frame_shown_late");
static CACHE_MISS: Label = Label::new(Subsystem::Cache, Level::Events, "test.cache_miss");
static READ: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "test.decoder_read");
static PHYSICS: Label = Label::new(Subsystem::Physics, Level::Telemetry, "test.physics_step");
static JOB_WAIT: Label = Label::new(Subsystem::Jobs, Level::Telemetry, "test.job_wait");
static CARD_PASS: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.card_pass");
static UNRELATED: Label = Label::new(Subsystem::Export, Level::Telemetry, "test.export_frame");

const fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

/// Где подставлена задержка.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Decoder,
    Job,
    None,
}

/// Намного больше обычного и любой заминки занятой машины.
const SLOW: Duration = ms(200);
const USUAL: Duration = ms(3);

/// Маленький движок: команда → план → кадр. Кадра нет в кеше, его читает поток декодера; рядом считается
/// физика, и кадр ждёт обоих. Экспорт тем временем занят своим и дольше всех.
fn show_frame(stand: &Stand, number: u64, fault: Fault) {
    let journal = &stand.journal;
    let [frame, plan] = [FrameId::new(number).into(), PlanId::new(number).into()];
    let _: [trace::Id; 2] = [frame, plan];
    let [reading, solving] = [number * 10, number * 10 + 1].map(JobId::new);
    let length = |slow| if fault == slow { SLOW } else { USUAL };
    let player = journal.writer(&common::WORKER).unwrap();
    let seek = player.event(&SEEK).about(OperationId::new(number)).send();
    player.event(&SEEK).about(plan).caused_by(seek).send();
    thread::scope(|scope| {
        scope.spawn(|| {
            let exporting = journal.writer(&common::WORKER).unwrap();
            let span = exporting.event(&UNRELATED).about(JobId::new(9999)).start();
            thread::sleep(SLOW * 2);
            span.end();
        });
        player.event(&ORDERED).about(frame).caused_by(plan).send();
        let missed = player
            .event(&CACHE_MISS)
            .about(frame)
            .caused_by(plan)
            .send();
        let (read_done, read) = mpsc::channel::<Option<EventId>>();
        let (solve_done, solved) = mpsc::channel::<Option<EventId>>();
        scope.spawn(move || {
            let decoder = journal.writer(&common::WORKER).unwrap();
            let span = decoder
                .event(&READ)
                .about(reading)
                .caused_by(missed)
                .start();
            thread::sleep(length(Fault::Decoder));
            let id = span.id();
            span.end();
            read_done.send(id).unwrap();
        });
        scope.spawn(move || {
            let physics = journal.writer(&common::WORKER).unwrap();
            let span = physics
                .event(&PHYSICS)
                .about(solving)
                .caused_by(frame)
                .start();
            thread::sleep(length(Fault::Job));
            let id = span.id();
            span.end();
            solve_done.send(id).unwrap();
        });
        let mut wait = player
            .event(&JOB_WAIT)
            .about(frame)
            .caused_by(reading)
            .caused_by(solving)
            .start();
        for done in [read, solved] {
            wait.caused_by(done.recv().unwrap());
        }
        let waited = wait.id();
        wait.end();
        let pass = player
            .event(&CARD_PASS)
            .about(frame)
            .caused_by(waited)
            .start();
        thread::sleep(USUAL);
        pass.end();
        player.event(&SHOWN).about(frame).send();
    });
}

fn detailed() -> Settings {
    let mut settings = on_disk();
    settings.memory.levels = Levels::everywhere(Level::Telemetry);
    settings.disk.levels = Levels::everywhere(Level::Telemetry);
    settings
}

fn guilty<'a>(explanation: &'a Explanation) -> &'a str {
    explanation.delays[0].entry.name()
}

/// Своё время отрезка с этим именем.
fn own_time(explanation: &Explanation, label: &'static Label) -> Duration {
    let mut delays = explanation.delays.iter();
    let delay = delays.find(|delay| delay.entry.name() == label.name());
    Duration::from_nanos(delay.unwrap().own_ns)
}

#[test]
fn the_records_point_at_the_real_reason() {
    let stand = stand(detailed());
    show_frame(&stand, 1, Fault::Decoder);
    show_frame(&stand, 2, Fault::Job);
    show_frame(&stand, 3, Fault::None);
    stand.flight.flush(PATIENCE);
    let memory = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let (disk, _) = stand.read_disk();
    for (place, story) in [("память", memory), ("диск", disk)] {
        check_frames(place, &story);
    }
}

fn check_frames(place: &str, story: &Story) {
    let late = story.explain(FrameId::new(1));
    assert_eq!(
        guilty(&late),
        READ.name(),
        "{place}: виноват декодер, а не ожидание его"
    );
    assert!(own_time(&late, &READ) >= SLOW);
    // Ожидание длилось столько же, но своего времени в нём почти нет.
    let wait = late
        .delays
        .iter()
        .find(|delay| delay.entry.name() == JOB_WAIT.name());
    let wait = wait.unwrap();
    assert!(
        wait.length_ns >= 150_000_000 && wait.own_ns < wait.length_ns / 4,
        "{wait:?}"
    );
    let points: Vec<&str> = late.points.iter().map(|entry| entry.name()).collect();
    assert!(points.contains(&SEEK.name()), "{points:?}");
    let miss = story.explain(late.delays[0].entry.id);
    let miss: Vec<&str> = miss.points.iter().map(|entry| entry.name()).collect();
    assert!(
        miss.contains(&CACHE_MISS.name()),
        "а читать пришлось из-за промаха: {miss:?}"
    );
    assert_eq!(
        story.touched_frames(late.delays[0].entry.id),
        [FrameId::new(1)]
    );
    assert!(late.is_certain(), "{place}: {late:?}");

    let late = story.explain(FrameId::new(2));
    assert_eq!(guilty(&late), PHYSICS.name(), "{place}");
    assert_eq!(
        story.touched_frames(late.delays[0].entry.id),
        [FrameId::new(2)]
    );
    // Параллельное не сложено: сумма всего больше самой жизни кадра, а каждое по отдельности — нет.
    let lived = late.lived.unwrap();
    let lived = lived.to.since(lived.from).unwrap();
    assert!(own_time(&late, &PHYSICS) <= lived);

    for frame in 1..=3 {
        let explanation = story.explain(FrameId::new(frame));
        let names: Vec<&str> = explanation
            .delays
            .iter()
            .map(|one| one.entry.name())
            .collect();
        assert!(
            !names.contains(&UNRELATED.name()),
            "чужая долгая работа ни при чём"
        );
    }
    let usual = story.explain(FrameId::new(3));
    assert!(own_time(&usual, &READ) < SLOW / 2);
}

/// Четвёртая беда — медленный приёмник самого журнала. Кадры он не держит, и винить его в них нельзя, а
/// сам он виден в состоянии.
#[test]
fn a_slow_journal_is_seen_as_itself_and_not_as_a_late_frame() {
    let mut settings = detailed();
    settings.disk.queue_bytes = 32 << 10;
    settings.disk.block_bytes = 4 << 10;
    let stand = stand(settings);
    stand.storages.set_stuck(true);
    show_frame(&stand, 1, Fault::Decoder);
    let writer = stand.writer();
    let mut step = 0;
    while stand.flight.status().disk.state != DiskState::Behind {
        common::write_steps(&writer, step..step + 1000);
        step += 1000;
        stand.flight.collect_now();
    }
    show_frame(&stand, 2, Fault::Decoder);
    let story = stand.flight.remembered(PATIENCE).unwrap();
    let late = story.explain(FrameId::new(2));
    assert_eq!(guilty(&late), READ.name());
    let status = stand.flight.status();
    assert!(status.disk.skipped_records > 0 && status.disk.queued_bytes > 0);
    stand.storages.set_stuck(false);
}

#[test]
fn without_details_the_limits_of_the_answer_are_named() {
    let mut settings = detailed();
    settings.memory.levels = Levels::everywhere(Level::Events);
    settings.disk.levels = Levels::everywhere(Level::Events);
    let stand = stand(settings);
    show_frame(&stand, 1, Fault::Decoder);
    let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let late = story.explain(FrameId::new(1));
    assert!(late.delays.is_empty(), "виноватый не выдуман");
    assert!(!late.is_certain());
    assert!(late.blind.contains(&SubsystemName(Subsystem::Decoding)));
    let points: Vec<&str> = late.points.iter().map(|entry| entry.name()).collect();
    assert_eq!(points, [SEEK.name(); 2], "но цепочка до команды видна");
    // Что кадр опоздал, известно и так.
    let lived = late.lived.unwrap();
    assert!(lived.to.since(lived.from).unwrap() >= SLOW);

    // Одной подсистемы хватает, чтобы назвать её, но не чтобы оправдать остальные.
    let levels = Levels::everywhere(Level::Events).with(Subsystem::Decoding, Level::Telemetry);
    let mut settings = (*stand.flight.settings()).clone();
    settings.memory.levels = levels;
    stand.flight.apply(settings);
    show_frame(&stand, 2, Fault::Decoder);
    let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let late = story.explain(FrameId::new(2));
    assert!(!late.is_certain());
    assert!(!late.blind.contains(&SubsystemName(Subsystem::Decoding)));
    assert!(late.blind.contains(&SubsystemName(Subsystem::Physics)));
    // Первый кадр от этого подробнее не стал: тогда декодер ещё молчал.
    let early = story.explain(FrameId::new(1));
    assert!(early.blind.contains(&SubsystemName(Subsystem::Decoding)));
}
