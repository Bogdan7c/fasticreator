//! Вопросы: одинаковые ответы из памяти, с диска и из пакета, страницы, причины, часы и потери.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{PATIENCE, STEP, Stand, all_on_one_page, on_disk, stand, write_steps};
use recorder::{
    Cancel, Draft, Evidence, Fact, Levels, LossReason, Missing, Offer, Package, Page, Period,
    Query, Scope, Settings, Story,
};
use std::{
    io::{self, Write},
    num::NonZeroUsize,
    path::Path,
    sync::Arc,
    time::Duration,
};
use trace::{
    ClockSample, DeviceClockSpec, EventId, FrameId, Id, JobId, Label, Level, OperationId, PlanId,
    RevisionId, Subsystem, Value, VariantId,
};

static COMMAND: Label = Label::new(Subsystem::Commands, Level::Events, "test.command");
static PLAN: Label = Label::new(Subsystem::Timeline, Level::Events, "test.plan");
static WORK: Label = Label::new(Subsystem::Physics, Level::Telemetry, "test.work");
static PASS: Label = Label::new(Subsystem::Card, Level::FrameSnapshot, "test.pass");
static SHOWN: Label = Label::new(Subsystem::Playback, Level::Events, "test.shown");
static CARD: Label = Label::thread(Subsystem::Card, "test.card");

struct Nothing;

impl Evidence for Nothing {
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }

    fn offers(&self, _period: Period) -> Vec<Offer> {
        Vec::new()
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, _key: &str, _to: &mut dyn Write, _cancel: &Cancel) -> io::Result<()> {
        Ok(())
    }
}

/// История двух кадров: у второго своя причина в другой ветке.
fn tell(stand: &Stand) -> EventId {
    let writer = stand.writer();
    let mut clock = stand
        .journal
        .device_clock(DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 50,
            samples_kept: NonZeroUsize::new(8).unwrap(),
        })
        .unwrap();
    clock
        .compare(ClockSample {
            device_nanoseconds: 1_000_000,
            processor: stand.journal.now(),
            error: Duration::from_micros(3),
        })
        .unwrap();
    for (operation, variant) in [(1, 10), (2, 20)] {
        writer
            .event(&COMMAND)
            .about(OperationId::new(operation))
            .about(RevisionId::new(operation))
            .about(VariantId::new(variant))
            .send();
    }
    writer
        .event(&PLAN)
        .about(PlanId::new(5))
        .caused_by(RevisionId::new(1))
        .send();
    let mut work = writer
        .event(&WORK)
        .about(JobId::new(7))
        .caused_by(PlanId::new(5))
        .start();
    work.value(Value::count(1));
    let worked = work.id().unwrap();
    work.end();
    writer
        .event(&PASS)
        .about(FrameId::new(100))
        .caused_by(JobId::new(7))
        .at(clock.id().stamp(1_500_000))
        .send();
    writer
        .event(&SHOWN)
        .about(FrameId::new(100))
        .caused_by(PlanId::new(5))
        .send();
    writer
        .event(&SHOWN)
        .about(FrameId::new(101))
        .caused_by(RevisionId::new(2))
        .send();
    worked
}

fn detailed() -> Settings {
    let mut settings = on_disk();
    settings.memory.levels = common::everything();
    settings.disk.levels = common::everything();
    settings
}

/// Один и тот же рассказ из трёх мест.
fn from_everywhere(stand: &Stand) -> [(&'static str, Story); 3] {
    stand.flight.flush(PATIENCE);
    let memory = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let (disk, _) = stand.read_disk();
    let again = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let settings = stand.flight.settings();
    let draft = Draft::new(again, Vec::new(), Arc::new(Nothing), &settings.package).unwrap();
    let target = Path::new("package");
    draft
        .export(target, &stand.storages, &Cancel::new())
        .unwrap();
    let mut package = Package::open(&stand.storages, target).unwrap();
    let (packed, check) = package.story(NonZeroUsize::MAX).unwrap().unwrap();
    assert!(check.is_whole());
    [("память", memory), ("диск", disk), ("пакет", packed)]
}

fn asked(scope: Scope) -> Query {
    Query {
        scope,
        ..all_on_one_page()
    }
}

fn names<'a>(story: &'a Story, query: &Query) -> Vec<&'a str> {
    let answer = story.answer(query);
    answer.rows.iter().map(|row| row.entry.name()).collect()
}

#[test]
fn memory_disk_and_package_answer_the_same() {
    let stand = stand(detailed());
    let worked = tell(&stand);
    let frame = Id::from(FrameId::new(100));
    let work = [WORK.name(); 2];
    for (place, story) in from_everywhere(&stand) {
        let names = |query: Query| names(&story, &query);
        assert_eq!(names(all_on_one_page()).len(), 8, "{place}");
        let about = Scope::About(OperationId::new(1).into());
        assert_eq!(names(asked(about)), [COMMAND.name()], "{place}");
        assert_eq!(
            names(asked(Scope::About(frame))),
            [PASS.name(), SHOWN.name()]
        );
        let of_variant = Scope::About(VariantId::new(20).into());
        assert_eq!(names(asked(of_variant)), [COMMAND.name()]);
        assert_eq!(
            names(asked(Scope::OriginsOf(frame))),
            [
                &[COMMAND.name(), PLAN.name()][..],
                &work,
                &[PASS.name(), SHOWN.name()]
            ]
            .concat(),
            "{place}: причины кадра 100 и ни слова о кадре 101"
        );
        let consequences = Scope::ConsequencesOf(OperationId::new(2).into());
        assert_eq!(names(asked(consequences)), [COMMAND.name()], "{place}");
        let consequences = Scope::ConsequencesOf(RevisionId::new(2).into());
        assert_eq!(names(asked(consequences)), [COMMAND.name(), SHOWN.name()]);
        assert_eq!(story.touched_frames(worked), [FrameId::new(100)], "{place}");
        assert_eq!(
            story.touched_frames(RevisionId::new(1)),
            [FrameId::new(100)]
        );
        let of_card = Query {
            subsystems: vec![Subsystem::Card, Subsystem::Physics],
            names: vec![PASS.name().to_owned()],
            ..all_on_one_page()
        };
        assert_eq!(names(of_card.clone()), [PASS.name()]);

        let answer = story.answer(&of_card);
        let time = answer.rows[0].time.unwrap();
        assert!(answer.clock_error_ns >= 3000 && time.error_ns == answer.clock_error_ns);
        assert!(
            answer.is_complete && answer.untimed == 0,
            "{place}: {:?}",
            answer.losses
        );
        // Полмиллисекунды после сверки, снятой до всех событий.
        let whole = story.answer(&all_on_one_page());
        let first = whole.rows[0].time.unwrap().at;
        assert!(time.at.nanoseconds() - first.nanoseconds() < 600_000);
    }
}

#[test]
fn pages_join_into_the_whole_even_when_the_story_is_read_anew() {
    let stand = stand(detailed());
    let writer = stand.writer();
    write_steps(&writer, 0..25);
    let limit = NonZeroUsize::new(4).unwrap();
    let mut query = Query {
        names: vec![STEP.name().to_owned()],
        ..Query::everything(Page::first(limit))
    };
    let mut seen = Vec::new();
    let mut pages = 0;
    loop {
        // Новое продолжает приходить, а страницы — нет, не сдвигаются.
        write_steps(&writer, 25 + pages..26 + pages);
        let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
        let answer = story.answer(&query);
        assert!(answer.rows.len() <= limit.get() && answer.matched > 25);
        seen.extend(answer.rows.iter().map(|row| common::index_of(row.entry)));
        pages += 1;
        if pages == 6 {
            break;
        }
        query.page.after = Some(answer.next.unwrap());
    }
    assert_eq!(seen, (0..24).collect::<Vec<_>>());
}

#[test]
fn an_answer_says_what_it_does_not_know() {
    let stand = stand(detailed());
    let before = stand.journal.now();
    let writer = stand.writer();
    writer
        .event(&SHOWN)
        .about(FrameId::new(1))
        .caused_by(JobId::new(404))
        .send();
    let silent = stand
        .journal
        .device_clock(DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 50,
            samples_kept: NonZeroUsize::MIN,
        })
        .unwrap();
    writer.event(&PASS).at(silent.id().stamp(5)).send();
    for (place, story) in from_everywhere(&stand) {
        let answer = story.answer(&asked(Scope::OriginsOf(FrameId::new(1).into())));
        let unknown: Vec<Id> = answer.unknown.iter().map(|id| id.0).collect();
        assert_eq!(unknown, [JobId::new(404).into()], "{place}");
        assert!(!answer.is_complete);
        let answer = story.answer(&all_on_one_page());
        assert_eq!(answer.untimed, 1, "{place}: часы никто не сверял");
        // О времени за краем рассказа молчание ничего не значит.
        let beyond = Query {
            during: Period {
                from: before,
                to: stand.journal.now() + Duration::from_secs(5),
            },
            ..all_on_one_page()
        };
        let answer = story.answer(&beyond);
        assert!(!answer.is_complete && answer.covered.unwrap().to < beyond.during.to);
        let json = serde_json::to_value(&answer).unwrap();
        assert_eq!(json["rows"][0]["entry"]["about"][0], "frame:1");
        assert_eq!(json["rows"][0]["entry"]["causes"][0], "job:404");
    }
}

/// Подсистему не записывали, и пустой ответ о ней не доказывает ничего.
#[test]
fn silence_of_a_subsystem_that_was_not_recorded_proves_nothing() {
    let mut settings = on_disk();
    let levels = Levels::everywhere(Level::Events).with(Subsystem::Physics, Level::Off);
    settings.memory.levels = levels.clone();
    settings.disk.levels = levels;
    let stand = stand(settings);
    let writer = stand.writer();
    writer.event(&WORK).about(JobId::new(7)).send();
    writer
        .event(&SHOWN)
        .about(FrameId::new(1))
        .caused_by(RevisionId::new(1))
        .send();
    writer.event(&COMMAND).about(RevisionId::new(1)).send();
    for (place, story) in from_everywhere(&stand) {
        let told = |query: Query| {
            let answer = story.answer(&query);
            assert_eq!(answer.is_complete, answer.blind.is_empty(), "{place}");
            let blind = answer.blind.iter().map(|name| name.0);
            (answer.matched, blind.collect::<Vec<_>>())
        };
        let of = |subsystem| Query {
            subsystems: vec![subsystem],
            ..all_on_one_page()
        };
        assert_eq!(told(of(Subsystem::Physics)), (0, vec![Subsystem::Physics]));
        assert_eq!(told(of(Subsystem::Playback)), (1, vec![]), "{place}");
        assert_eq!(told(all_on_one_page()), (2, vec![Subsystem::Physics]));
        let deeper = Query {
            depth: Level::Trace,
            ..of(Subsystem::Playback)
        };
        assert_eq!(told(deeper), (1, vec![Subsystem::Playback]));
        // Причины прячутся в телеметрии, а её не писал никто.
        let origins = Query {
            scope: Scope::OriginsOf(FrameId::new(1).into()),
            ..of(Subsystem::Playback)
        };
        assert_eq!(told(origins).1, Subsystem::ALL);
        // Метка, которой нет ни разу: на каком уровне её пишут, неизвестно, и обещать нечего.
        let named = |name: &str| Query {
            names: vec![name.to_owned()],
            ..all_on_one_page()
        };
        assert_eq!(told(named(WORK.name())).1, Subsystem::ALL);
        assert_eq!(told(named(SHOWN.name())), (1, vec![]));
    }
}

/// Сверка часов осталась в удалённом файле, а новые записи перевести всё равно есть чем.
#[test]
fn device_time_is_known_even_when_the_file_with_the_comparison_is_gone() {
    let stand = stand(detailed());
    let mut clock = stand
        .journal
        .device_clock(DeviceClockSpec {
            name: &CARD,
            drift_parts_per_million: 50,
            samples_kept: NonZeroUsize::new(8).unwrap(),
        })
        .unwrap();
    clock
        .compare(ClockSample {
            device_nanoseconds: 1_000_000,
            processor: stand.journal.now(),
            error: Duration::from_micros(3),
        })
        .unwrap();
    write_steps(&stand.writer(), 0..1);
    stand.flight.flush(PATIENCE);
    let first = stand.storages.names(common::FOLDER).remove(0);
    // Новый файл того же включения: прежний закрыт по сроку.
    let mut settings = detailed();
    settings.disk.segment_length = Duration::from_secs(1);
    stand.flight.apply(settings);
    let pass = || {
        let stamp = clock.id().stamp(1_500_000);
        stand.writer().event(&PASS).at(stamp).send();
        stand.flight.flush(PATIENCE);
    };
    pass();
    let second = stand.storages.names(common::FOLDER).remove(1);
    std::thread::sleep(Duration::from_millis(1100));
    pass();
    for file in [first, second] {
        stand.storages.delete(common::FOLDER, &file);
    }
    let (story, checks) = stand.read_disk();
    assert_eq!((checks.len(), story.entries().len()), (1, 1));
    assert!(story.on_processor(story.entries()[0].at).is_some());
}

#[test]
fn a_limited_reading_keeps_the_newest_and_admits_it() {
    let stand = stand(on_disk());
    write_steps(&stand.writer(), 0..100);
    stand.flight.flush(PATIENCE);
    let mut journal = recorder::Journal::open(&stand.storages, Path::new(common::FOLDER)).unwrap();
    let session = journal.sessions().unwrap().remove(0);
    let ten = NonZeroUsize::new(10).unwrap();
    let (story, _) = journal.read(&session, Period::ALWAYS, ten).unwrap();
    assert_eq!(common::steps(&story), (90..100).collect::<Vec<_>>());
    assert_eq!(story.losses()[0].reason, LossReason::ReadLimit);
    assert!(!story.answer(&all_on_one_page()).is_complete);
    let last = &story.entries()[9];
    let during = Period {
        from: last.written,
        to: last.written,
    };
    let answer = story.answer(&Query {
        during,
        ..all_on_one_page()
    });
    assert!(answer.is_complete, "этого мига предел не задел");
    assert!(answer.rows.iter().any(|row| row.entry == last));
}
