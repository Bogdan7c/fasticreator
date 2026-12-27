//! Снимок интервала: последние секунды или время до и после события.
use crate::{
    clock::{ClockBook, Estimate, Moment, Stamp},
    graph::CauseGraph,
    label::Directory,
    lane::Cut,
    loss::{Bounds, Loss, add_loss},
    nearest::{Kept, Nearest},
    reader::Reader,
    record::Record,
    recorder::Recorder,
};
use std::{fmt, time::Duration};

/// Интервал по времени укладки записей, оба края включены.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub from: Moment,
    pub to: Moment,
    /// Ради чего снимают. Если памяти на всё не хватит, останутся записи, ближние к этому моменту.
    pub focus: Moment,
}

impl Interval {
    pub fn contains(self, moment: Moment) -> bool {
        (self.from..=self.to).contains(&moment)
    }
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
            focus: trigger,
        }
    }
}

/// Всё, что известно об интервале.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub interval: Interval,
    /// До какого момента журнал прочитан: всё, что положено не позже, есть здесь или в потерях.
    pub read_until: Moment,
    /// В каких пределах интервала хватило памяти на каждую запись. За ними записи есть не все: чьи пропали,
    /// говорят потери [`OverMemory`](crate::LossReason::OverMemory).
    pub unabridged: Interval,
    pub losses: Vec<Loss>,
    pub clocks: ClockBook,
    records: Vec<Kept>,
    directory: Directory,
}

impl Snapshot {
    /// Сколько памяти занимает в снимке одна запись: столько же, сколько в кольце.
    pub const BYTES_PER_RECORD: usize = Kept::BYTES;

    /// По порядку укладки.
    pub fn records(&self) -> impl DoubleEndedIterator<Item = Record> + Clone {
        // Каждую уже разбирали при чтении, поэтому непонятных среди них нет.
        self.records
            .iter()
            .filter_map(|kept| kept.decoded(&self.directory))
    }

    /// Сколько записей в снимке.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Возвращает системе память захвата, которая не понадобилась: для снимка, который хранят долго.
    pub fn release_spare_memory(&mut self) {
        self.records.shrink_to_fit();
    }

    /// Дочитан ли интервал до конца. Чего при этом не хватает, говорят [`losses`](Self::losses).
    pub fn is_finished(&self) -> bool {
        self.read_until >= self.interval.to
    }

    /// Есть ли здесь всё, что случилось за интервал, до последней записи.
    pub fn is_complete(&self) -> bool {
        self.is_finished() && self.losses.is_empty()
    }

    /// Время записи на часах процессора. `None` — часы источника не сверяли, перевод неизвестен.
    pub fn on_processor(&self, stamp: Stamp) -> Option<Estimate> {
        self.clocks.on_processor(stamp)
    }

    pub fn causes(&self) -> CauseGraph {
        CauseGraph::of(self.records())
    }
}

/// Системе неоткуда взять память, отданную захвату.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoMemory {
    pub asked_bytes: usize,
}

impl fmt::Display for NoMemory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "для захвата журнала не нашлось {} байт памяти",
            self.asked_bytes
        )
    }
}

impl std::error::Error for NoMemory {}

/// Интервал, который ещё собирают. Прошлое уже забрано и не вытеснится, будущее ждёт
/// [`collect`](Self::collect).
pub struct Capture {
    recorder: Recorder,
    reader: Reader,
    interval: Interval,
    nearest: Nearest,
    losses: Vec<Loss>,
}

impl Capture {
    /// Всё, что лежит в кольцах сейчас. Место берётся ровно под это.
    pub(crate) fn of_everything(recorder: &Recorder, interval: Interval) -> Self {
        let reader = interval.reader(recorder);
        let cut = reader.cut();
        let room = Vec::with_capacity(reader.most_waiting(&cut));
        Self::begin(recorder, interval, reader, &cut, room)
    }

    /// Интервал, под который отдано столько памяти.
    pub(crate) fn within(
        recorder: &Recorder,
        interval: Interval,
        memory_bytes: usize,
    ) -> Result<Self, NoMemory> {
        let mut room = Vec::new();
        room.try_reserve_exact(memory_bytes / Kept::BYTES)
            .map_err(|_| NoMemory {
                asked_bytes: memory_bytes,
            })?;
        let reader = interval.reader(recorder);
        let cut = reader.cut();
        Ok(Self::begin(recorder, interval, reader, &cut, room))
    }

    fn begin(
        recorder: &Recorder,
        interval: Interval,
        reader: Reader,
        cut: &Cut,
        room: Vec<Kept>,
    ) -> Self {
        let mut capture = Self {
            recorder: recorder.clone(),
            reader,
            interval,
            nearest: Nearest::new(interval.focus, room),
            losses: Vec::new(),
        };
        capture.collect_until(cut);
        capture
    }

    /// Забирает появившееся с прошлого раза. Звать чаще, чем оборачиваются кольца: что вытеснят между
    /// вызовами, попадёт в потери.
    pub fn collect(&mut self) {
        if !self.is_finished() {
            self.collect_until(&self.reader.cut());
        }
    }

    /// Дочитан ли интервал до конца и дождался ли каждой записи, которую застал начатой. Поток, застрявший
    /// посреди записи навсегда, не даст этому случиться: сколько его ждать, решает владелец.
    pub fn is_finished(&self) -> bool {
        self.reader.read_until() >= self.interval.to && self.reader.is_settled()
    }

    /// Отдаёт собранное, даже если интервал ещё не кончился.
    pub fn finish(self) -> Snapshot {
        let read_until = self.reader.read_until();
        let (unsettled, directory) = self.reader.finish();
        let mut losses = self.losses;
        for loss in unsettled {
            add_loss(&mut losses, loss);
        }
        losses.extend(self.nearest.losses(&directory));
        Snapshot {
            interval: self.interval,
            read_until,
            unabridged: self.nearest.unabridged(self.interval),
            losses,
            clocks: self.recorder.clock_book(),
            records: self.nearest.into_records(),
            directory,
        }
    }

    fn collect_until(&mut self, cut: &Cut) {
        let nearest = &mut self.nearest;
        let losses = self
            .reader
            .advance(cut, |record, words| nearest.offer(&record, words));
        for loss in losses {
            add_loss(&mut self.losses, loss);
        }
    }
}

impl Interval {
    fn reader(self, recorder: &Recorder) -> Reader {
        let Self { from, to, .. } = self;
        Reader::within(recorder.clone(), Bounds { from, to })
    }
}
