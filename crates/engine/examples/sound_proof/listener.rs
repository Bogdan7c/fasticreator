//! Читает журнал, пока звук идёт, и складывает из записей ряды чисел. Замер не вмешивается в тракт: всё это движок пишет и сам.
use std::{collections::BTreeMap, time::Duration};
use trace::{
    EventId, Level, Limits, Lost, Moment, Number, Phase, Reader, Record, Recorder, Start, Subsystem,
};

/// Один кусок сведения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub began: Moment,
    pub took: Duration,
    /// Сколько отсчётов оставалось в запасе у карты, когда за кусок взялись.
    pub stock: u64,
}

/// Один ответ видеокарты графу.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    pub at: Moment,
    /// Сколько поток звука ждал его стоя.
    pub waited: Duration,
    /// Сколько следующих блоков к этому мигу было уже готово. `None` — видеокарта не ответила.
    pub ready: Option<u64>,
}

/// Что рассказал журнал.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub pieces: Vec<Piece>,
    pub answers: Vec<Answer>,
    /// Сколько раз случилось каждое событие звука.
    pub times: BTreeMap<&'static str, u64>,
    /// Столько записей вытеснили раньше, чем их прочли: счёт тогда неполон.
    pub lost: u64,
}

impl Heard {
    pub fn count(&self, name: &str) -> u64 {
        self.times.get(name).copied().unwrap_or(0)
    }
}

pub struct Listener {
    reader: Reader,
    /// Начатые куски: с каким запасом.
    open: BTreeMap<EventId, (Moment, u64)>,
    heard: Heard,
}

/// Колец хватает всем потокам движка, а глубины — на секунду самого частого письма.
const THREADS: usize = 48;
const RECORDS: std::num::NonZeroUsize = std::num::NonZeroUsize::new(1 << 14).unwrap();

/// Журнал замера: только звук, остальное молчит и ничего не стоит.
pub fn recorder() -> Result<Recorder, String> {
    let limits = Limits {
        memory_bytes: Limits::memory_for(THREADS, RECORDS),
        records_per_thread: RECORDS,
    };
    let recorder =
        Recorder::new(limits).map_err(|error| format!("журнал не завёлся: {error:?}"))?;
    recorder.set_every_level(Level::Off);
    recorder.set_level(Subsystem::Sound, Level::Telemetry);
    Ok(recorder)
}

impl Listener {
    pub fn new(recorder: &Recorder) -> Self {
        Self {
            reader: recorder.reader(Start::Now),
            open: BTreeMap::new(),
            heard: Heard::default(),
        }
    }

    /// Забирает всё новое. Приходить надо чаще, чем кольцо идёт по кругу.
    pub fn listen(&mut self) {
        let Self {
            reader,
            open,
            heard,
        } = self;
        let losses = reader.read_each(|record| hear(&record, open, heard));
        for loss in losses {
            let (Lost::Exactly(records) | Lost::AtMost(records)) = loss.records;
            heard.lost += records;
        }
    }

    pub fn finish(mut self) -> Heard {
        self.listen();
        self.heard
    }
}

fn hear(record: &Record, open: &mut BTreeMap<EventId, (Moment, u64)>, heard: &mut Heard) {
    let name = record.label.name();
    match (name, record.phase) {
        ("sound.block", Phase::Begin) => {
            open.insert(
                record.id,
                (record.written, whole(record, "buffered").unwrap_or(0)),
            );
        }
        ("sound.block", Phase::End) => {
            let begun = record.opening().and_then(|opening| open.remove(&opening));
            if let Some((began, stock)) = begun {
                heard.pieces.push(Piece {
                    began,
                    took: record.written.since(began).unwrap_or_default(),
                    stock,
                });
            }
        }
        ("sound.graph.block", _) => heard.answers.push(Answer {
            at: record.written,
            waited: Duration::from_nanos(whole(record, "waited").unwrap_or(0)),
            ready: whole(record, "ready"),
        }),
        (_, Phase::Instant) => *heard.times.entry(name).or_default() += 1,
        _ => {}
    }
}

fn whole(record: &Record, name: &str) -> Option<u64> {
    match record.value(name)?.number {
        Number::Whole(number) => u64::try_from(number).ok(),
        Number::Real(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroUsize;
    use trace::Label;

    static MARK: Label = Label::new(Subsystem::Sound, Level::Events, "example.sound_proof.mark");

    /// Кольцо обошло круг, пока его не читали: пропавшее посчитано, и отчёт не выдаст неполный счёт за полный.
    #[test]
    fn records_pushed_out_before_reading_are_counted() {
        const WRITTEN: u64 = 100;
        let depth = NonZeroUsize::new(8).unwrap();
        let limits = Limits {
            memory_bytes: Limits::memory_for(2, depth),
            records_per_thread: depth,
        };
        let recorder = Recorder::new(limits).unwrap();
        recorder.set_every_level(Level::Events);
        let writer = recorder.writer(&MARK).unwrap();
        let mut listener = Listener::new(&recorder);
        writer.event(&MARK).send();
        listener.listen();
        for _ in 0..WRITTEN {
            writer.event(&MARK).send();
        }
        let heard = listener.finish();
        assert!(heard.lost > 0, "{heard:?}");
        assert_eq!(heard.count(MARK.name()) + heard.lost, WRITTEN + 1);
    }
}
