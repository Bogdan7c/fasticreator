//! Признаки беды по-настоящему закрепляют время вокруг себя.
mod causes;
mod closing;
mod reports;

use super::{BlackBox, signals};
use recorder::{Reading, Settings, TriggerKind};
use std::{
    thread,
    time::{Duration, Instant},
};
use trace::{Label, Recorder, Subsystem, Value};

static WRITER: Label = Label::thread(Subsystem::Tools, "test.black_box");

/// Сколько ждать собирающий поток, прежде чем считать, что он не сработает.
const PATIENCE: Duration = Duration::from_secs(10);

fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.triggers.after = Duration::ZERO;
    settings
}

/// Пишет одну запись о беде в свой журнал и отдаёт виды фрагментов, которые из этого вышли.
fn pinned(settings: Settings, label: &'static Label, value: Option<Value>) -> Vec<TriggerKind> {
    let journal = Recorder::new(settings.rings()).unwrap();
    let black_box = BlackBox::on(journal.clone(), settings);
    let writer = journal.writer(&WRITER).unwrap();
    let mut event = writer.event(label);
    if let Some(value) = value {
        event.value(value).send();
    } else {
        event.send();
    }
    // Следом заведомая беда другого вида: увидев её, собиратель прочитал и проверяемую запись.
    writer.event(&gpu::journal::LOST).send();
    let deadline = Instant::now() + PATIENCE;
    loop {
        let status = black_box.status().unwrap();
        let fired = status.fragments.iter().flat_map(|fragment| {
            std::iter::once(fragment.fired)
                .chain(fragment.also.iter().copied())
                .map(|fired| fired.kind)
        });
        let fired: Vec<_> = fired.collect();
        if fired.contains(&TriggerKind::DeviceLost) || Instant::now() >= deadline {
            return fired;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn every_sign_of_trouble_pins_a_moment() {
    for signal in signals::table() {
        let value = match (signal.reading, signal.kind) {
            (Reading::Value(_), TriggerKind::MemoryShortage) => Some(Value::ratio(0.99)),
            (Reading::Value(_), _) => Some(Value::duration(Duration::from_secs(1))),
            _ => None,
        };
        let fired = pinned(settings(), signal.label, value);
        assert!(
            fired.contains(&signal.kind),
            "{} не сработал: {fired:?}",
            signal.label.name()
        );
    }
}

#[test]
fn a_frame_late_by_less_than_the_threshold_is_not_a_trouble() {
    let barely = Value::duration(Duration::from_millis(5));
    let fired = pinned(settings(), &media_engine::journal::LATE, Some(barely));
    assert!(!fired.contains(&TriggerKind::LongFrame), "{fired:?}");
}

/// Когда видеопамять «почти кончилась», решает человек: одна и та же запись при одном пороге беда, при другом — нет.
#[test]
fn the_share_of_video_memory_that_counts_as_trouble_is_chosen() {
    for (over_percent, is_trouble) in [(95, false), (90, true), (80, true)] {
        let mut settings = settings();
        settings.triggers.memory_shortage.over_percent = over_percent;
        let fired = pinned(settings, &gpu::journal::FILLED, Some(Value::ratio(0.9)));
        let has_fired = fired.contains(&TriggerKind::MemoryShortage);
        assert_eq!(has_fired, is_trouble, "порог {over_percent}: {fired:?}");
    }
}

#[test]
fn a_journal_that_cannot_start_says_why_and_keeps_working() {
    let mut black_box = BlackBox::absent(settings());
    black_box.fail(super::Broken::JournalTaken);
    assert_eq!(black_box.broken(), Some(&super::Broken::JournalTaken));
    assert!(black_box.status().is_none());
    assert!(black_box.keep_last(Duration::from_secs(60)).is_err());
    black_box.note_failed_export();
    black_box.stop();
}
