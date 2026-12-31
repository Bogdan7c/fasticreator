//! Окно и сборка монтажа рассказывают о себе в общий журнал: сколько собирали и почему.
use super::*;
use crate::engine::journal::{REBUILT, WhyRebuilt};
use trace::{Level, Moment, Number, Phase, Record};

static LISTENED: Label = Label::thread(Subsystem::Tools, "test.window");

/// Окно с настоящим проигрывателем. Соседние проверки пишут в тот же журнал, поэтому свои записи узнают по роли потока.
struct Listened {
    window: Window,
    shared: SharedJournal,
}

impl Listened {
    fn new() -> Self {
        let shared = shared_journal(&BlackBoxSettings::default());
        shared.journal.set_every_level(Level::Telemetry);
        trace::name_thread(&LISTENED);
        let mut window = Window::new();
        let gpu = media_engine::test_support::own_gpu();
        let playback = EnginePlayback::new(gpu, Arc::new(|| {})).unwrap();
        let app = window.app();
        app.playback.use_device(Box::new(playback));
        app.replace_document(Project::new(Default::default()), DocumentOrigin::New);
        window.settle();
        Self { window, shared }
    }

    fn told(&self, label: &str, since: Moment) -> Vec<Record> {
        let kept = self.shared.journal.last(Duration::from_secs(600));
        let own = kept.records().filter(|record| {
            record.written >= since
                && record.role == Some(&LISTENED)
                && record.label.name() == label
        });
        own.collect()
    }

    fn add_a_shape(&mut self) -> RevisionId {
        let length = Time::try_from_secs_f64(4.0).unwrap();
        let range = TimeRange::new(Time::ZERO, length).unwrap();
        let spec = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        let app = self.window.app();
        app.apply_command(EditorCommand::ConnectClip { spec });
        RevisionId::new(app.controller.revision().value())
    }
}

fn whole(record: &Record, name: &str) -> i64 {
    match record.value(name).map(|value| value.number) {
        Some(Number::Whole(number)) => number,
        other => panic!("{name}: {other:?}"),
    }
}

/// Правка — одна пересборка, и названа та самая версия. Пока ничего не меняется, монтаж не собирают вовсе.
#[test]
fn an_edit_rebuilds_the_timeline_once_and_says_why() {
    let mut listened = Listened::new();
    let since = listened.shared.journal.now();
    let revision = listened.add_a_shape();
    listened.window.settle();
    let rebuilt = listened.told(REBUILT.name(), since);
    let edited = WhyRebuilt::Edited as i64;
    let begun: Vec<&Record> = rebuilt
        .iter()
        .filter(|record| record.phase == Phase::Begin && whole(record, "why") == edited)
        .collect();
    let [begun] = begun[..] else {
        panic!("одна правка — одна пересборка: {rebuilt:?}");
    };
    assert!(begun.causes().any(|cause| cause == revision.into()));
    let ended = rebuilt.iter().filter(|record| record.phase == Phase::End);
    let handed = ended.filter(|record| whole(record, "result") == 2);
    assert_eq!(handed.count(), 1);

    let since = listened.shared.journal.now();
    listened.window.settle();
    let idle = listened.told(REBUILT.name(), since);
    assert!(idle.is_empty(), "без перемен собирают заново: {idle:?}");
}

/// Каждый проход окна — один отрезок, а слов сообщения в журнале нет: только то, что оно было.
#[test]
fn the_window_tells_its_frames_and_that_it_said_something() {
    let mut listened = Listened::new();
    let since = listened.shared.journal.now();
    for _ in 0..4 {
        listened.window.harness.step();
    }
    let frames = listened.told("interface.frame", since);
    let begun = frames.iter().filter(|own| own.phase == Phase::Begin);
    let ended = frames.iter().filter(|own| own.phase == Phase::End);
    assert_eq!((begun.count(), ended.count()), (4, 4));
    assert_eq!(listened.told("interface.notice", since).len(), 0);
    listened.window.app().state.notify("secret.mov is gone");
    let notices = listened.told("interface.notice", since);
    let [notice] = &notices[..] else {
        panic!("{notices:?}");
    };
    assert!(!format!("{notice:?}").contains("secret"));
}
