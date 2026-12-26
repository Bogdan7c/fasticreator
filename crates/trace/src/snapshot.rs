//! Снимок интервала: последние секунды или время до и после события.
use crate::{
    clock::{ClockBook, Estimate, Moment, Stamp},
    graph::CauseGraph,
    reader::{Loss, Reader, Start, add_loss},
    record::Record,
    recorder::Recorder,
};
use std::time::Duration;

/// Интервал по времени укладки записей, оба края включены.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub from: Moment,
    pub to: Moment,
}

/// Сколько брать до и после события.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub before: Duration,
    pub after: Duration,
}

impl Window {
    /// Интервал вокруг момента: своего [`Recorder::now`] или [`Record::written`] записи, которая сработала
    /// как триггер.
    pub fn around(self, trigger: Moment) -> Interval {
        Interval {
            from: trigger - self.before,
            to: trigger + self.after,
        }
    }
}

/// Всё, что известно об интервале.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub interval: Interval,
    /// До какого момента журнал прочитан. Раньше конца интервала — снимок ещё неполон.
    pub read_until: Moment,
    /// По порядку укладки.
    pub records: Vec<Record>,
    pub losses: Vec<Loss>,
    /// Прочитаны, но не уместились в память, отданную снимку.
    pub over_limit: u64,
    pub clocks: ClockBook,
}

impl Snapshot {
    /// Дочитан ли интервал до конца. О потерях говорит [`losses`](Self::losses).
    pub fn is_finished(&self) -> bool {
        self.read_until > self.interval.to
    }

    /// Время записи на часах процессора. `None` — часы источника не сверяли, перевод неизвестен.
    pub fn on_processor(&self, stamp: Stamp) -> Option<Estimate> {
        self.clocks.on_processor(stamp)
    }

    pub fn causes(&self) -> CauseGraph {
        CauseGraph::of(&self.records)
    }
}

/// Интервал, который ещё собирают. Прошлое уже забрано и не вытеснится, будущее ждёт
/// [`collect`](Self::collect).
pub struct Capture {
    recorder: Recorder,
    reader: Reader,
    snapshot: Snapshot,
    records_limit: usize,
}

impl Capture {
    pub(crate) fn new(recorder: &Recorder, interval: Interval, memory_bytes: usize) -> Self {
        let mut capture = Self {
            recorder: recorder.clone(),
            reader: recorder.reader(Start::Since(interval.from)),
            snapshot: Snapshot {
                interval,
                read_until: interval.from,
                records: Vec::new(),
                losses: Vec::new(),
                over_limit: 0,
                clocks: ClockBook::default(),
            },
            records_limit: memory_bytes / size_of::<Record>(),
        };
        capture.collect();
        capture
    }

    /// Забирает появившееся с прошлого раза. Звать чаще, чем оборачиваются кольца: что вытеснят между
    /// вызовами, попадёт в потери.
    pub fn collect(&mut self) -> &Snapshot {
        if self.snapshot.is_finished() {
            return &self.snapshot;
        }
        // Момент снимается до чтения: всё, что положат позже, этот проход вправе не увидеть.
        let read_until = self.recorder.now();
        let batch = self.reader.read();
        self.make_room(batch.records.len());
        let snapshot = &mut self.snapshot;
        let Interval { from, to } = snapshot.interval;
        let is_inside = |record: &Record| (from..=to).contains(&record.written);
        for record in batch.records.into_iter().filter(is_inside) {
            if snapshot.records.len() < self.records_limit {
                snapshot.records.push(record);
            } else {
                snapshot.over_limit += 1;
            }
        }
        for loss in batch.losses {
            add_loss(&mut snapshot.losses, loss);
        }
        snapshot.read_until = read_until;
        &self.snapshot
    }

    /// Место под столько записей. Обычный рост вектора удвоением вышел бы за отданную память.
    fn make_room(&mut self, records: usize) {
        let kept = &mut self.snapshot.records;
        let needed = kept.len().saturating_add(records).min(self.records_limit);
        if needed > kept.capacity() {
            let doubled = kept.capacity().saturating_mul(2);
            let target = doubled.clamp(needed, self.records_limit);
            kept.reserve_exact(target - kept.len());
        }
    }

    /// Отдаёт собранное, даже если интервал ещё не кончился.
    pub fn finish(mut self) -> Snapshot {
        self.snapshot
            .records
            .sort_by_key(|record| (record.written, record.id));
        self.snapshot.clocks = self.recorder.clock_book();
        self.snapshot
    }
}
