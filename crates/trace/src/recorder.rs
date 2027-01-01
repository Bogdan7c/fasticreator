//! Журнал: уровни, память и часы, общие для всех, кто пишет и читает.
use crate::{
    clock::{ClockBook, DeviceClock, DeviceClockId, DeviceClockSpec, Moment, Track},
    label::Label,
    lane::{Lanes, Rings},
    levels::{Level, Levels, Subsystem},
    loss::{Bounds, Loss, LossList},
    reader::{Reader, Start},
    refusals::RefusedPlace,
    snapshot::{Capture, Interval, NoMemory, Snapshot},
    writer::Writer,
};
use std::{
    fmt,
    num::NonZeroUsize,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Сколько памяти отдано журналу. Чисел по умолчанию у крейта нет: их называет владелец настроек.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Предел на все кольца вместе со счётом потерь. Из него выходит, сколько потоков могут писать одновременно.
    pub memory_bytes: usize,
    /// Глубина одного кольца: сколько последних записей помнит поток.
    pub records_per_thread: NonZeroUsize,
}

impl Limits {
    /// Сколько памяти нужно, чтобы писать могли столько потоков сразу.
    pub const fn memory_for(threads: usize, records_per_thread: NonZeroUsize) -> usize {
        Lanes::bytes_per_lane(records_per_thread.get())
            .saturating_mul(threads)
            .saturating_add(Lanes::FIXED_BYTES)
    }

    /// Сколько потоков смогут писать одновременно.
    pub const fn threads(self) -> usize {
        self.memory_bytes.saturating_sub(Lanes::FIXED_BYTES)
            / Lanes::bytes_per_lane(self.records_per_thread.get())
    }
}

/// В отведённую память не помещается ни одно кольцо.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryTooSmall {
    pub given_bytes: usize,
    pub needed_bytes: usize,
}

impl fmt::Display for MemoryTooSmall {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "журналу отдано {} байт, а с одним кольцом нужно {}",
            self.given_bytes, self.needed_bytes
        )
    }
}

impl std::error::Error for MemoryTooSmall {}

/// Все кольца заняты другими пишущими.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoFreeRing {
    pub threads: usize,
}

impl fmt::Display for NoFreeRing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "все кольца журнала заняты: {}", self.threads)
    }
}

impl std::error::Error for NoFreeRing {}

/// Часов устройств уже столько, сколько различает запись.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyClocks;

impl fmt::Display for TooManyClocks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "часов устройств больше {}", DeviceClockId::MOST)
    }
}

impl std::error::Error for TooManyClocks {}

/// Состояние журнала для индикатора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub memory_limit: usize,
    /// Сколько памяти занято сейчас: кольца, которыми хоть раз пользовались, и сверки часов.
    pub memory_used: usize,
    pub threads_limit: usize,
    pub threads_writing: usize,
    pub written: u64,
    /// Вытеснено новыми записями.
    pub displaced: u64,
    /// Не записано вовсе: потоку не досталось кольца. Чьи это записи, говорит [`Recorder::losses`].
    pub unplaced: u64,
}

struct Shared {
    limits: Limits,
    levels: Levels,
    lanes: Arc<Lanes>,
    /// Замок берут, только заводя новые часы и снимая снимок: запись события его не касается.
    clocks: Mutex<Vec<Arc<Track>>>,
    /// Начало отсчёта всех [`Moment`].
    epoch: Instant,
}

/// Журнал событий. Копия дешёвая: все копии — один и тот же журнал.
#[derive(Clone)]
pub struct Recorder(Arc<Shared>);

impl Recorder {
    /// Новый журнал. Все подсистемы выключены, память под кольца берётся по мере надобности.
    pub fn new(limits: Limits) -> Result<Self, MemoryTooSmall> {
        let lanes = NonZeroUsize::new(limits.threads()).ok_or(MemoryTooSmall {
            given_bytes: limits.memory_bytes,
            needed_bytes: Limits::memory_for(1, limits.records_per_thread),
        })?;
        Ok(Self(Arc::new(Shared {
            limits,
            levels: Levels::all_off(),
            lanes: Arc::new(Lanes::new(lanes, limits.records_per_thread)),
            clocks: Mutex::default(),
            epoch: Instant::now(),
        })))
    }

    pub fn level(&self, subsystem: Subsystem) -> Level {
        self.0.levels.of(subsystem)
    }

    pub fn set_level(&self, subsystem: Subsystem, level: Level) {
        self.0.levels.set(subsystem, level);
    }

    pub fn set_every_level(&self, level: Level) {
        for subsystem in Subsystem::ALL {
            self.set_level(*subsystem, level);
        }
    }

    /// Попадёт ли метка в журнал. Нужен, только если сами числа для записи дорого считать.
    #[inline]
    pub fn admits(&self, label: &Label) -> bool {
        self.0.levels.admits(label.subsystem(), label.level())
    }

    pub fn now(&self) -> Moment {
        self.moment(Instant::now())
    }

    /// Момент, снятый раньше обычным `Instant`.
    pub fn moment(&self, instant: Instant) -> Moment {
        let start = Moment::from_nanoseconds(0);
        match instant.checked_duration_since(self.0.epoch) {
            Some(passed) => start + passed,
            None => start - self.0.epoch.duration_since(instant),
        }
    }

    /// Своё кольцо, занятое заранее: память берётся здесь, даже если запись сейчас выключена. Нужно
    /// потоку, которому нельзя ни выделять память, ни ждать, например обработчику звука. Остальным хватает
    /// [`event`](crate::event).
    pub fn writer(&self, role: &'static Label) -> Result<Writer, NoFreeRing> {
        let lanes = &self.0.lanes;
        Writer::take(self, lanes.number_thread(), Some(role)).ok_or(NoFreeRing {
            threads: lanes.count(),
        })
    }

    /// Новый читатель. Их может быть сколько угодно.
    pub fn reader(&self, start: Start) -> Reader {
        Reader::new(self.clone(), start)
    }

    /// Всё, что записано за интервал и ещё не вытеснено. Пишущие при этом не останавливаются. Записи
    /// занимают не больше самих колец, а предел колец уже задан.
    ///
    /// Поток, застигнутый посреди записи, не ждут: чего из-за него может не хватать, сказано в потерях
    /// [`BeingWritten`](crate::LossReason::BeingWritten).
    pub fn snapshot(&self, interval: Interval) -> Snapshot {
        Capture::of_everything(self, interval).finish()
    }

    /// Последние `length` времени.
    pub fn last(&self, length: Duration) -> Snapshot {
        let to = self.now();
        self.snapshot(Interval {
            from: to - length,
            to,
            focus: to,
        })
    }

    /// Начинает собирать интервал: забирает уже записанное сразу, пока его не вытеснили, а будущее — по
    /// мере вызовов [`Capture::collect`]. На записи уйдёт не больше `memory_bytes`: они берутся сразу
    /// целиком, чтобы не просить памяти в разгар инцидента. Не хватит — останутся ближние к
    /// [`Interval::focus`].
    pub fn capture(&self, interval: Interval, memory_bytes: usize) -> Result<Capture, NoMemory> {
        Capture::within(self, interval, memory_bytes)
    }

    /// Заводит часы устройства. Их память отдельная: её размер задаёт `samples_kept`.
    pub fn device_clock(&self, spec: DeviceClockSpec) -> Result<DeviceClock, TooManyClocks> {
        let mut clocks = self.clocks();
        let id = DeviceClockId::from_index(clocks.len()).ok_or(TooManyClocks)?;
        let track = Arc::new(Track::new(spec));
        clocks.push(track.clone());
        Ok(DeviceClock::new(id, track))
    }

    /// Сверки всех часов: по ним время устройства переводится на часы процессора.
    pub fn clock_book(&self) -> ClockBook {
        let tracks = self.clocks().clone();
        ClockBook(tracks.iter().map(|track| track.history()).collect())
    }

    pub fn status(&self) -> Status {
        let Shared { lanes, limits, .. } = &*self.0;
        let sum = |count: fn(&Rings) -> u64| lanes.used().map(|(_, rings)| count(rings)).sum();
        let clocks: usize = self.clocks().iter().map(|track| track.bytes()).sum();
        Status {
            memory_limit: limits.memory_bytes,
            memory_used: lanes.bytes() + clocks,
            threads_limit: lanes.count(),
            threads_writing: lanes.taken(),
            written: sum(|rings| rings.records.written()),
            displaced: sum(|rings| rings.records.displaced()),
            unplaced: lanes.refusals().read().map(|refused| refused.records).sum(),
        }
    }

    /// С какого момента в кольцах лежит всё записанное: раньше него что-нибудь уже вытеснено. `None` — не
    /// вытеснено ничего. По нему видно, сколько последних секунд помнит память.
    pub fn whole_since(&self) -> Option<Moment> {
        let lanes = self.0.lanes.used();
        lanes.filter_map(|(_, rings)| rings.oldest_kept()).max()
    }

    /// Что каждый поток уже потерял с начала журнала, прочитал это кто-нибудь до того или нет.
    pub fn losses(&self) -> Vec<Loss> {
        let lanes = &self.0.lanes;
        let mut losses = LossList::new(Bounds::ALWAYS);
        for (_, rings) in lanes.used() {
            let displaced = 0..rings.records.displaced();
            let whenever = Moment::EARLIEST..=Moment::LATEST;
            losses.add_displaced(rings, displaced, whenever);
        }
        for refused in lanes.refusals().read() {
            losses.add_refused(&refused, 0, Moment::EARLIEST);
        }
        losses.found
    }

    pub(crate) fn lanes(&self) -> &Arc<Lanes> {
        &self.0.lanes
    }

    pub(crate) fn count_refused(&self, place: RefusedPlace, role: Option<&'static Label>) {
        let lanes = &self.0.lanes;
        lanes
            .refusals()
            .count(place, role, || lanes.moment(|| self.now()));
        lanes.bell().ring();
    }

    /// Под этим замком только читают и дополняют список: упавший поток не мог оставить его испорченным.
    fn clocks(&self) -> MutexGuard<'_, Vec<Arc<Track>>> {
        self.0.clocks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
