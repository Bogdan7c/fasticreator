//! Кто кого ждал: край ожидания, часы с погрешностью и записи, которых не хватает.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{Stand, quiet, stand};
use recorder::{Explanation, Levels, Query, Scope, Story};
use std::{num::NonZeroUsize, time::Duration};
use trace::{
    ClockSample, DeviceClock, DeviceClockSpec, EventId, FrameId, Id, JobId, Label, Level, Moment,
    Subsystem, Writer,
};

static WAIT: Label = Label::new(Subsystem::Jobs, Level::Telemetry, "test.wait");
static READ: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "test.read");
static SOLVE: Label = Label::new(Subsystem::Physics, Level::Telemetry, "test.solve");
static PASS: Label = Label::new(Subsystem::Card, Level::Telemetry, "test.pass");
static ORDERED: Label = Label::new(Subsystem::Playback, Level::Events, "test.ordered");
static CARD: Label = Label::thread(Subsystem::Card, "test.card");

const FRAME: FrameId = FrameId::new(1);
const JOB: JobId = JobId::new(7);

/// Сцена, у которой время отрезков назначено, а не измерено.
struct Scene {
    stand: Stand,
    writer: Writer,
    began: Moment,
}

impl Scene {
    fn new() -> Self {
        let mut settings = quiet();
        settings.memory.levels = Levels::everywhere(Level::Telemetry);
        let stand = stand(settings);
        let writer = stand.writer();
        let began = stand.journal.now();
        // Назначенное время уже прошло: будущего в журнале не бывает.
        std::thread::sleep(Duration::from_millis(320));
        writer.event(&ORDERED).about(FRAME).at(began).send();
        Self {
            stand,
            writer,
            began,
        }
    }

    fn at(&self, microseconds: u64) -> Moment {
        self.began + Duration::from_micros(microseconds)
    }

    /// Кадр ждёт работу: от первой миллисекунды до двухсот двадцатой.
    fn wait_for_job(&self) {
        let mut wait = self.writer.event(&WAIT);
        let wait = wait.about(FRAME).caused_by(JOB);
        wait.span(self.at(1_000), self.at(220_000));
    }

    fn story(&self) -> Story {
        self.stand.flight.remembered(common::PATIENCE).unwrap()
    }

    fn card_clock(&self, error: Duration) -> DeviceClock {
        let spec = DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 0,
            samples_kept: NonZeroUsize::MIN,
        };
        let mut clock = self.stand.journal.device_clock(spec).unwrap();
        let sample = ClockSample {
            device_nanoseconds: 0,
            processor: self.began,
            error,
        };
        clock.compare(sample).unwrap();
        clock
    }
}

fn blamed(late: &Explanation) -> (&'static str, u64) {
    let first = &late.delays[0];
    let labels = [&WAIT, &READ, &SOLVE, &PASS].into_iter();
    let mut names = labels.map(|label| label.name());
    let name = names.find(|name| *name == first.entry.name());
    (name.unwrap(), first.own_ns / 1_000_000)
}

/// Результат отдан, и ожидание кончилось раньше, чем работа закрыла свой отрезок.
#[test]
fn work_that_closes_a_moment_after_the_wait_is_still_the_reason() {
    // Работа начиналась и до ожидания, и уже при нём.
    let ends = [219_990, 220_000, 220_050];
    let cases = ends.map(|end| [(0, end, 0), (20_000, end, 19)]);
    for (start, end, waited_before) in cases.into_iter().flatten() {
        let scene = Scene::new();
        let mut read = scene.writer.event(&READ);
        read.about(JOB).span(scene.at(start), scene.at(end));
        scene.wait_for_job();
        let story = scene.story();
        let late = story.explain(FRAME);
        assert_eq!(blamed(&late).0, READ.name(), "конец {end}: {late:?}");
        assert!(late.is_certain(), "конец {end}: {late:?}");
        assert_eq!(late.delays[1].own_ns / 1_000_000, waited_before);
    }
}

/// То же, когда работа сослалась на заказавший её кадр: ждёт по-прежнему кадр работу, а не наоборот.
#[test]
fn work_that_names_its_frame_does_not_wait_for_it() {
    for (end, own) in [(100_000, 98), (219_950, 217), (220_050, 218)] {
        let scene = Scene::new();
        let mut solve = scene.writer.event(&SOLVE);
        let solve = solve.about(JOB).caused_by(FRAME);
        solve.span(scene.at(2_000), scene.at(end));
        scene.wait_for_job();
        let story = scene.story();
        let late = story.explain(FRAME);
        let solve = late
            .delays
            .iter()
            .find(|one| one.entry.name() == SOLVE.name());
        assert_eq!(solve.unwrap().own_ns / 1_000_000, own, "конец {end}");
        assert!(late.is_certain(), "{late:?}");
    }
}

/// Работа пережила ожидание надолго и началась раньше него: ждали её или нет, записи не говорят.
#[test]
fn work_that_outlives_the_wait_by_far_is_not_blamed_with_certainty() {
    let scene = Scene::new();
    let mut read = scene.writer.event(&READ);
    read.about(JOB).span(scene.at(0), scene.at(300_000));
    scene.wait_for_job();
    // Кадр прожил дольше обоих.
    scene
        .writer
        .event(&ORDERED)
        .about(FRAME)
        .at(scene.at(310_000))
        .send();
    let story = scene.story();
    let late = story.explain(FRAME);
    let unclear: Vec<&str> = late.unclear.iter().map(|entry| entry.name()).collect();
    assert_eq!(unclear, [READ.name()]);
    assert!(!late.is_certain());
}

/// Проход карты кончился позже ожидания лишь по неточным часам.
#[test]
fn the_error_of_clocks_takes_part_in_the_verdict() {
    let explained = |error: Duration, pass_end: u64| {
        let scene = Scene::new();
        let clock = scene.card_clock(error);
        let stamp = |microseconds: u64| clock.id().stamp(microseconds as i64 * 1000);
        let mut wait = scene.writer.event(&WAIT);
        wait.about(FRAME)
            .caused_by(FrameId::new(2))
            .span(scene.at(149_000), scene.at(200_000));
        // Кадр 2 — чужая картинка, которую рисует тот же проход.
        let mut other = scene.writer.event(&PASS);
        other
            .about(FrameId::new(2))
            .span(stamp(150_000), stamp(pass_end));
        let story = scene.story();
        let late = story.explain(FRAME);
        let wait = late
            .delays
            .iter()
            .find(|one| one.entry.name() == "test.wait");
        (wait.unwrap().own_ns / 1_000_000, late.is_certain())
    };
    let exact = Duration::from_micros(1);
    assert_eq!(explained(exact, 190_000), (11, true));
    // На 8 мс позже ожидания: точные часы не дают сказать, его ли ждали, а при неточных это «вместе».
    assert_eq!(explained(exact, 208_000), (51, false));
    assert_eq!(explained(Duration::from_millis(10), 208_000), (1, true));
    // Ошибка больше отрыва виноватого от остальных: виноват ли он, уже не доказано.
    assert_eq!(explained(Duration::from_millis(30), 208_000), (1, false));
}

fn origins(story: &Story) -> recorder::Answer<'_> {
    story.answer(&Query {
        scope: Scope::OriginsOf(FRAME.into()),
        ..common::all_on_one_page()
    })
}

/// Причин больше, чем помещается в запись: последняя, она же настоящая, в неё не попала.
#[test]
fn causes_that_did_not_fit_into_a_record_leave_a_doubt() {
    for jobs in [4, 12] {
        let scene = Scene::new();
        let jobs: Vec<JobId> = (1..=jobs).map(JobId::new).collect();
        for (place, job) in jobs.iter().enumerate() {
            let end = if place + 1 == jobs.len() {
                219_000
            } else {
                9_000
            };
            let mut read = scene.writer.event(&READ);
            read.about(*job).span(scene.at(2_000), scene.at(end));
        }
        let mut wait = scene.writer.event(&WAIT);
        let wait = wait.about(FRAME).caused_by_each(jobs.iter().copied());
        let wait: Option<EventId> = wait.span(scene.at(1_000), scene.at(220_000));
        let story = scene.story();
        let late = story.explain(FRAME);
        let answer = origins(&story);
        if jobs.len() == 4 {
            assert_eq!(blamed(&late).0, READ.name());
            assert!(late.is_certain() && answer.is_complete, "{late:?}");
            continue;
        }
        assert!(!late.is_certain());
        assert_eq!(late.cut[0].id, wait.unwrap(), "названо, где именно не всё");
        assert!(!answer.is_complete);
        assert_eq!(answer.cut, [recorder::IdText(Id::from(wait.unwrap()))]);
        // Просто перечню записей это не мешает.
        assert!(story.answer(&common::all_on_one_page()).is_complete);
    }
}

/// Каждое «не знаю» само по себе лишает уверенности.
#[test]
fn every_kind_of_doubt_takes_certainty_away() {
    let certain = |spoil: &dyn Fn(&Scene)| {
        let scene = Scene::new();
        let mut read = scene.writer.event(&READ);
        read.about(JOB).span(scene.at(20_000), scene.at(210_000));
        spoil(&scene);
        scene.wait_for_job();
        let story = scene.story();
        let late = story.explain(FRAME);
        let doubts = [
            late.unfinished.len(),
            late.untimed.len(),
            late.losses.len(),
            late.unknown.len(),
        ];
        assert_eq!(blamed(&late).0, READ.name());
        (late.is_certain(), doubts)
    };
    assert_eq!(certain(&|_| {}), (true, [0; 4]));
    let unfinished = certain(&|scene| {
        let mut solve = scene.writer.event(&SOLVE);
        let span = solve.about(JOB).at(scene.at(30_000)).start();
        // Конец не наступит, пока идёт проверка.
        std::mem::forget(span);
    });
    assert_eq!(unfinished, (false, [1, 0, 0, 0]));
    let untimed = certain(&|scene| {
        let spec = DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 0,
            samples_kept: NonZeroUsize::MIN,
        };
        let silent = scene.stand.journal.device_clock(spec).unwrap().id();
        let mut pass = scene.writer.event(&PASS);
        pass.about(JOB).span(silent.stamp(1), silent.stamp(2));
    });
    assert_eq!(untimed, (false, [0, 1, 0, 0]));
    let unknown = certain(&|scene| {
        let mut solve = scene.writer.event(&SOLVE);
        let solve = solve.about(JOB).caused_by(JobId::new(404));
        solve.span(scene.at(30_000), scene.at(31_000));
    });
    assert_eq!(unknown, (false, [0, 0, 0, 1]));
    let lost = certain(&|scene| {
        // Чужое кольцо обернулось: среди вытесненного могло быть что угодно.
        let other = scene.stand.writer();
        common::write_steps(&other, 0..3000);
    });
    assert_eq!(lost, (false, [0, 0, 1, 0]));
}

/// Одна работа на 80 мс и два чтения по 40 подряд держали кадр поровну. Самый долгий отрезок тут ничего не доказывает: считают всё время
/// каждой причины. Почти поровну — то же самое, а явный перевес виноват наверняка, сколько бы кусков в нём ни было.
#[test]
fn an_equal_share_is_not_blamed_with_certainty() {
    let cases: [(&[u64], bool); 6] = [
        (&[40, 40], false),
        (&[37, 37], false),
        (&[43, 43], false),
        // Чтение впереди наверняка, но первым в списке стоит не оно: за самый долгий отрезок не ручаются.
        (&[40, 40, 40], false),
        (&[20, 20], true),
        (&[], true),
    ];
    for (reads, is_certain) in cases {
        let scene = Scene::new();
        let mut from = 1_000;
        let mut solve = scene.writer.event(&SOLVE);
        solve
            .about(FRAME)
            .span(scene.at(from), scene.at(from + 80_000));
        from += 80_000;
        for read in reads {
            let to = from + read * 1000;
            let mut event = scene.writer.event(&READ);
            event.about(FRAME).span(scene.at(from), scene.at(to));
            from = to;
        }
        let story = scene.story();
        let late = story.explain(FRAME);
        assert_eq!(blamed(&late), (SOLVE.name(), 80));
        assert_eq!(late.is_certain(), is_certain, "{reads:?}: {late:?}");
    }
}
