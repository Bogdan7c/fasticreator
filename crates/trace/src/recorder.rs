//! Журнал: уровни, память и часы, общие для всех, кто пишет и читает.
use crate::{
    clock::{ClockBook, DeviceClock, DeviceClockId, DeviceClockSpec, Moment, Track},
    label::{Directory, Label},
    lane::{Lanes, Rings},
    levels::{Level, Levels, Subsystem},
    reader::{Loss, Reader, Start, losses},
    snapshot::{Capture, Interval, Snapshot},
    writer::Writer,
};
use std::{
    fmt,
    num::NonZeroUsize,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Сколько памяти отдано журналу. Чисел по умолчанию у крейта нет: их называет владелец настроек.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Предел на все кольца вместе. Из него выходит, сколько потоков могут писать одновременно.
    pub memory_bytes: usize,
    /// Глубина одного кольца: сколько последних записей помнит поток.
    pub records_per_thread: NonZeroUsize,
}

impl Limits {
    /// Сколько памяти нужно, чтобы писать могли столько потоков сразу.
    pub const fn memory_for(threads: usize, records_per_thread: NonZeroUsize) -> usize {
        Lanes::bytes_per_lane(records_per_thread.get()).saturating_mul(threads)
    }

    /// Сколько потоков смогут писать одновременно.
    pub const fn threads(self) -> usize {
        self.memory_bytes / Lanes::bytes_per_lane(self.records_per_thread.get())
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
            "журналу отдано {} байт, а одному кольцу нужно {}",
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
    /// Не записано вовсе: потоку не досталось кольца.
    pub unplaced: u64,
}

struct Shared {
    limits: Limits,
    levels: Levels,
    lanes: Arc<Lanes>,
    unplaced: AtomicU64,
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
            unplaced: AtomicU64::new(0),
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
        Writer::take(self, Some(role)).ok_or(NoFreeRing {
            threads: self.0.lanes.count(),
        })
    }

    /// Новый читатель. Их может быть сколько угодно.
    pub fn reader(&self, start: Start) -> Reader {
        Reader::new(self.clone(), start)
    }

    /// Всё, что записано за интервал и ещё не вытеснено. Пишущие при этом не останавливаются.
    pub fn snapshot(&self, interval: Interval) -> Snapshot {
        // Снимок не больше самих колец, а их предел уже задан.
        self.capture(interval, usize::MAX).finish()
    }

    /// Последние `length` времени.
    pub fn last(&self, length: Duration) -> Snapshot {
        let to = self.now();
        self.snapshot(Interval {
            from: to - length,
            to,
        })
    }

    /// Начинает собирать интервал: забирает уже записанное сразу, пока его не вытеснили, а будущее — по
    /// мере вызовов [`Capture::collect`]. На записи уйдёт не больше `memory_bytes`.
    pub fn capture(&self, interval: Interval, memory_bytes: usize) -> Capture {
        Capture::new(self, interval, memory_bytes)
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
            unplaced: self.unplaced(),
        }
    }

    /// Сколько записей каждого потока уже вытеснено новыми.
    pub fn displaced(&self) -> Vec<Loss> {
        let mut directory = Directory::default();
        let shares = self
            .0
            .lanes
            .used()
            .flat_map(|(_, rings)| rings.shares(0..rings.records.displaced(), None));
        losses(shares, &mut directory)
    }

    pub(crate) fn lanes(&self) -> &Arc<Lanes> {
        &self.0.lanes
    }

    pub(crate) fn unplaced(&self) -> u64 {
        self.0.unplaced.load(Ordering::Relaxed)
    }

    pub(crate) fn count_unplaced(&self) {
        self.0.unplaced.fetch_add(1, Ordering::Relaxed);
    }

    /// Под этим замком только читают и дополняют список: упавший поток не мог оставить его испорченным.
    fn clocks(&self) -> MutexGuard<'_, Vec<Arc<Track>>> {
        self.0.clocks.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
