//! Уровни: подсистемы включаются порознь, а более подробный уровень включает все предыдущие.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{WORKER, limits};
use trace::{Label, Level, Recorder, Start, Subsystem};

static OPENED: Label = Label::new(Subsystem::Files, Level::Events, "levels.opened");
static CACHED: Label = Label::new(Subsystem::Files, Level::Telemetry, "levels.cached");
static PASS: Label = Label::new(Subsystem::Files, Level::FrameSnapshot, "levels.pass");
static WAIT: Label = Label::new(Subsystem::Files, Level::Trace, "levels.wait");
static NEIGHBOUR: Label = Label::new(Subsystem::Export, Level::Events, "levels.neighbour");

#[test]
fn every_level_writes_its_own_and_everything_simpler_in_its_subsystem_only() {
    let recorder = Recorder::new(limits(1, 64)).unwrap();
    let writer = recorder.writer(&WORKER).unwrap();
    let mut reader = recorder.reader(Start::Beginning);
    let mut written_at = |level| {
        recorder.set_level(Subsystem::Files, level);
        for label in [&OPENED, &CACHED, &PASS, &WAIT, &NEIGHBOUR] {
            assert_eq!(writer.event(label).send().is_some(), recorder.admits(label));
        }
        let records = reader.read().records;
        records
            .iter()
            .map(|record| record.label.name())
            .collect::<Vec<_>>()
    };
    let names = [
        "levels.opened",
        "levels.cached",
        "levels.pass",
        "levels.wait",
    ];
    assert_eq!(written_at(Level::Off), [""; 0], "новый журнал молчит");
    assert_eq!(written_at(Level::Events), names[..1]);
    assert_eq!(written_at(Level::Telemetry), names[..2]);
    assert_eq!(written_at(Level::FrameSnapshot), names[..3]);
    assert_eq!(written_at(Level::Trace), names);
    assert_eq!(written_at(Level::Off), [""; 0], "выключается на ходу");

    recorder.set_every_level(Level::Events);
    assert_eq!(written_at(Level::Off), ["levels.neighbour"]);
    assert_eq!(recorder.level(Subsystem::Files), Level::Off);
    assert_eq!(recorder.level(Subsystem::Export), Level::Events);
}

#[test]
fn settings_survive_a_round_trip_through_names() {
    for level in Level::ALL {
        assert_eq!(Level::named(level.name()), Some(*level));
    }
    for subsystem in Subsystem::ALL {
        assert_eq!(Subsystem::named(subsystem.name()), Some(*subsystem));
    }
    assert_eq!(Level::named("everything"), None);
}

#[test]
fn a_record_carries_the_schema_of_its_label() {
    trace::declare(&[&OPENED, &WAIT]);
    let known = trace::known_labels();
    for label in [&OPENED, &WAIT] {
        assert_eq!(known.iter().filter(|known| **known == label).count(), 1);
    }
    assert_eq!(
        (WAIT.subsystem(), WAIT.level()),
        (Subsystem::Files, Level::Trace)
    );
}
