//! Как часто заглядывать в кольца. Проходы здесь делает сама проверка: сколько записей успело прийти между ними, решает
//! она, а не скорость компьютера.
#![allow(clippy::unwrap_used)]
use super::*;
use crate::{chapter::Opening, disk::Run, storage::Folders, trigger::Reading};
use trace::{Label, Value, Writer};

static WORKER: Label = Label::thread(Subsystem::Jobs, "test.worker");
static STEP: Label =
    Label::new(Subsystem::Jobs, Level::Events, "test.step").with_values(&["index"]);
static FAILED: Label = Label::new(Subsystem::Files, Level::Events, "test.failed");

const RING: u32 = 1024;
const LONGEST: Duration = Duration::from_millis(100);

/// Сборщик без своего потока. Пишет он только в память, поэтому к файлам не обращается.
struct Rounds {
    collector: Collector,
    writer: Writer,
}

impl Rounds {
    fn new() -> Self {
        let mut settings = Settings::default();
        settings.memory.records_per_thread = RING;
        settings.pace.collect_every = LONGEST;
        let recorder = Recorder::new(settings.rings()).unwrap();
        let run = Run {
            storages: Arc::new(Folders),
            name: "test".into(),
            next_file: Arc::default(),
            opening: Opening {
                moment: recorder.now(),
                unix_milliseconds: 0,
            },
            holds: Default::default(),
            missed: Default::default(),
        };
        let signal = Signal {
            kind: TriggerKind::Error,
            label: &FAILED,
            reading: Reading::Occurrence,
        };
        let settings = Arc::new(settings);
        let history = Arc::default();
        let mut collector = Collector::new(recorder.clone(), run, vec![signal], settings, history);
        collector.begin();
        let writer = recorder.writer(&WORKER).unwrap();
        Self { collector, writer }
    }

    /// Приходит столько записей, и сборщик заглядывает. Ответ — через сколько он заглянет снова.
    fn after(&mut self, records: u32) -> Duration {
        for index in 0..u64::from(records) {
            self.writer.event(&STEP).value(Value::count(index)).send();
        }
        match self.collector.turn(&Requests::new()) {
            Rest::For(length) => length,
            Rest::UntilNews(_) => panic!("только что писали, и заглядывать надо"),
        }
    }
}

/// Срок между проходами назначен для тихой жизни. В бурю рекордер заглядывает всё чаще, а когда она стихла, возвращается к
/// назначенному сроку.
#[test]
fn a_storm_makes_the_recorder_look_more_often() {
    let mut rounds = Rounds::new();
    assert_eq!(rounds.after(1), LONGEST, "тихо");
    // Больше половины кольца за проход: ещё немного, и записи начали бы пропадать.
    for halved in [2, 4, 8, 16] {
        assert_eq!(rounds.after(RING * 3 / 4), LONGEST / halved);
    }
    assert_eq!(rounds.after(RING / 4), LONGEST / 16, "срок уже подходящий");
    for calmer in [8, 4, 2, 1, 1] {
        assert_eq!(rounds.after(1), LONGEST / calmer);
    }
}

/// Кольцо обернулось раньше, чем в него заглянули: записи уже потеряны, и медлить нельзя. Но и чаще миллисекунды
/// заглядывать незачем.
#[test]
fn losses_hurry_the_recorder_down_to_a_millisecond() {
    let mut rounds = Rounds::new();
    assert_eq!(rounds.after(RING * 3), LONGEST / 2);
    let last = (0..10).map(|_| rounds.after(RING * 3)).last();
    assert_eq!(last, Some(SHORTEST_REST));
}
