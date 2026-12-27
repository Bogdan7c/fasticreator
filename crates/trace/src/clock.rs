//! Время записей. У процессора и видеокарты часы разные: чужое время хранится как есть, а перевод на часы
//! процессора считается по сверкам и всегда называет погрешность.
use crate::{label::Label, recorder::Recorder, ring::Ring};
use std::{
    num::NonZeroUsize,
    ops::{Add, Sub},
    sync::Arc,
    time::{Duration, Instant},
};

/// Момент на монотонных часах процессора: наносекунды от запуска журнала. Отрицательный — раньше запуска.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(i64);

/// Дольше 292 лет не бывает: край берётся вместо переполнения.
fn nanoseconds_of(duration: Duration) -> i64 {
    i64::try_from(duration.as_nanos()).unwrap_or(i64::MAX)
}

impl Moment {
    /// Раньше любой записи и позже любой записи.
    pub(crate) const EARLIEST: Self = Self(i64::MIN);
    pub(crate) const LATEST: Self = Self(i64::MAX);

    /// Ближайший более поздний.
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    pub const fn from_nanoseconds(nanoseconds: i64) -> Self {
        Self(nanoseconds)
    }

    pub const fn nanoseconds(self) -> i64 {
        self.0
    }

    /// Сколько прошло с `earlier`. `None` — он на самом деле позже.
    pub fn since(self, earlier: Self) -> Option<Duration> {
        let nanoseconds = self.0.checked_sub(earlier.0)?;
        u64::try_from(nanoseconds).ok().map(Duration::from_nanos)
    }
}

impl Add<Duration> for Moment {
    type Output = Self;

    fn add(self, duration: Duration) -> Self {
        Self(self.0.saturating_add(nanoseconds_of(duration)))
    }
}

impl Sub<Duration> for Moment {
    type Output = Self;

    fn sub(self, duration: Duration) -> Self {
        Self(self.0.saturating_sub(nanoseconds_of(duration)))
    }
}

/// Чьи часы. Одни общие часы у всех потоков и по одним на каждое устройство: видеокарту, звуковой выход.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClockId {
    Processor,
    Device(DeviceClockId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceClockId(u8);

impl DeviceClockId {
    /// Наибольшее число устройств: их номер занимает в записи один байт, а ноль отдан процессору.
    pub(crate) const MOST: usize = u8::MAX as usize;

    pub(crate) fn from_index(index: usize) -> Option<Self> {
        u8::try_from(index + 1).ok().map(Self)
    }

    pub(crate) const fn index(self) -> usize {
        self.0 as usize - 1
    }
}

impl ClockId {
    /// Часы одним байтом: так они лежат в записи и в журнале на диске. Ноль — процессор.
    pub const fn code(self) -> u8 {
        match self {
            Self::Processor => 0,
            Self::Device(DeviceClockId(number)) => number,
        }
    }

    pub const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Processor,
            number => Self::Device(DeviceClockId(number)),
        }
    }
}

/// Время вместе с часами, по которым оно снято.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub clock: ClockId,
    pub nanoseconds: i64,
}

impl From<Moment> for Stamp {
    fn from(moment: Moment) -> Self {
        Self {
            clock: ClockId::Processor,
            nanoseconds: moment.0,
        }
    }
}

/// Всё, чем называют время события.
pub trait When {
    fn stamp(self, recorder: &Recorder) -> Stamp;
}

impl When for Stamp {
    fn stamp(self, _recorder: &Recorder) -> Stamp {
        self
    }
}

impl When for Moment {
    fn stamp(self, _recorder: &Recorder) -> Stamp {
        self.into()
    }
}

impl When for Instant {
    fn stamp(self, recorder: &Recorder) -> Stamp {
        recorder.moment(self).into()
    }
}

/// Часы устройства: описание от того, кто с устройством работает.
#[derive(Clone, Copy, Debug)]
pub struct DeviceClockSpec {
    pub name: &'static Label,
    /// Насколько ход этих часов в любой миг может расходиться с процессорными, в миллионных долях. Отсюда
    /// растёт погрешность вдали от сверок. Своё подстраивание у процессорных часов тоже входит в это число.
    pub drift_parts_per_million: u32,
    /// Сколько последних сверок помнить: время старше них переводится всё грубее.
    pub samples_kept: NonZeroUsize,
}

/// Сверка: оба времени сняты как можно ближе друг к другу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockSample {
    pub device_nanoseconds: i64,
    pub processor: Moment,
    /// Насколько два времени могли разойтись при самом снятии.
    pub error: Duration,
}

/// Момент на часах процессора и на сколько он может быть неверен в каждую сторону.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Estimate {
    pub moment: Moment,
    pub error: Duration,
}

/// Часы устройства ушли дальше, чем позволяет их ход: устройство перезапустилось или сбросило счётчик.
/// Прежние записи переводятся по прежним сверкам, а для новых нужны новые часы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockJumped {
    pub previous: ClockSample,
    pub rejected: ClockSample,
}

impl std::fmt::Display for ClockJumped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "часы устройства прыгнули: {:?} после {:?}",
            self.rejected, self.previous
        )
    }
}

impl std::error::Error for ClockJumped {}

const SAMPLE_WORDS: usize = 3;

/// Сверки одних часов: пишет владелец часов, читает любой снимок.
pub(crate) struct Track {
    spec: DeviceClockSpec,
    samples: Ring<SAMPLE_WORDS>,
}

impl Track {
    pub fn new(spec: DeviceClockSpec) -> Self {
        Self {
            spec,
            samples: Ring::new(spec.samples_kept),
        }
    }

    pub fn bytes(&self) -> usize {
        size_of::<Self>() + Ring::<SAMPLE_WORDS>::slots_bytes(self.spec.samples_kept.get())
    }

    fn push(&self, sample: ClockSample) {
        self.samples.push(&[
            sample.device_nanoseconds as u64,
            sample.processor.0 as u64,
            nanoseconds_of(sample.error) as u64,
        ]);
    }

    pub fn history(&self) -> ClockHistory {
        let read = |position| {
            let [device, processor, error] = self.samples.read(position)?;
            Some(ClockSample {
                device_nanoseconds: device as i64,
                processor: Moment(processor as i64),
                error: Duration::from_nanos(error),
            })
        };
        ClockHistory {
            name: self.spec.name,
            drift_parts_per_million: self.spec.drift_parts_per_million,
            samples: (self.samples.displaced()..self.samples.written())
                .filter_map(read)
                .collect(),
        }
    }
}

/// Часы одного устройства. Держит их тот, кто умеет их сверять.
pub struct DeviceClock {
    id: DeviceClockId,
    track: Arc<Track>,
    last: Option<ClockSample>,
}

impl DeviceClock {
    pub(crate) fn new(id: DeviceClockId, track: Arc<Track>) -> Self {
        Self {
            id,
            track,
            last: None,
        }
    }

    pub const fn id(&self) -> DeviceClockId {
        self.id
    }

    /// Запоминает новую сверку. Сверка, которая при своей погрешности неотличима от прошлой, ничего не
    /// добавляет и пропускается.
    pub fn compare(&mut self, sample: ClockSample) -> Result<(), ClockJumped> {
        if let Some(previous) = self.last {
            let device =
                i128::from(sample.device_nanoseconds) - i128::from(previous.device_nanoseconds);
            let processor = i128::from(sample.processor.0) - i128::from(previous.processor.0);
            let drift = self.track.spec.drift_parts_per_million;
            let allowed = nanoseconds_of(sample.error)
                .saturating_add(nanoseconds_of(previous.error))
                .saturating_add(drifted(drift, processor));
            if (device - processor).abs() > i128::from(allowed) {
                return Err(ClockJumped {
                    previous,
                    rejected: sample,
                });
            }
            if device <= 0 || processor <= 0 {
                return Ok(());
            }
        }
        self.track.push(sample);
        self.last = Some(sample);
        Ok(())
    }
}

impl DeviceClockId {
    /// Время этих часов, уже переведённое из тактов в наносекунды.
    pub const fn stamp(self, nanoseconds: i64) -> Stamp {
        Stamp {
            clock: ClockId::Device(self),
            nanoseconds,
        }
    }
}

const MILLION: u128 = 1_000_000;

/// На сколько часы устройства могли уйти за такой срок на часах процессора.
fn drifted(parts_per_million: u32, processor_elapsed: i128) -> i64 {
    let drift =
        (processor_elapsed.unsigned_abs() * u128::from(parts_per_million)).div_ceil(MILLION);
    i64::try_from(drift).unwrap_or(i64::MAX)
}

/// На сколько мог уйти процессор, пока часы устройства прошли столько. Это чуть больше: медленные часы
/// показывают меньше времени, чем прошло, а доля считается от прошедшего.
fn drifted_by_device(parts_per_million: u32, device_elapsed: i128) -> i64 {
    // Часы, которым позволено стоять, о времени не говорят ничего.
    let Some(slowest) = MILLION
        .checked_sub(parts_per_million.into())
        .filter(|rate| *rate > 0)
    else {
        return i64::MAX;
    };
    let drift = (device_elapsed.unsigned_abs() * u128::from(parts_per_million)).div_ceil(slowest);
    i64::try_from(drift).unwrap_or(i64::MAX)
}

/// Сверки одних часов, снятые вместе со снимком журнала.
#[derive(Clone, Debug)]
pub struct ClockHistory {
    pub name: &'static Label,
    pub drift_parts_per_million: u32,
    /// По порядку времени: и часы устройства, и часы процессора растут.
    pub samples: Vec<ClockSample>,
}

impl ClockHistory {
    /// Перевод времени по этим сверкам.
    pub fn comparisons(&self) -> Comparisons<'_> {
        Comparisons {
            drift_parts_per_million: self.drift_parts_per_million,
            samples: &self.samples,
        }
    }
}

/// Сверки одних часов, откуда бы их ни взяли: из журнала в памяти или из файла.
#[derive(Clone, Copy, Debug)]
pub struct Comparisons<'a> {
    pub drift_parts_per_million: u32,
    /// По порядку времени: и часы устройства, и часы процессора растут.
    pub samples: &'a [ClockSample],
}

impl Comparisons<'_> {
    /// Время на часах процессора. `None` — сверок нет, и перевод неизвестен.
    pub fn on_processor(&self, device_nanoseconds: i64) -> Option<Estimate> {
        let after = self
            .samples
            .partition_point(|sample| sample.device_nanoseconds < device_nanoseconds);
        let earlier = after
            .checked_sub(1)
            .and_then(|index| self.samples.get(index));
        let later = self.samples.get(after);
        match (earlier, later) {
            (Some(earlier), Some(later)) => Some(self.between(earlier, later, device_nanoseconds)),
            (Some(only), None) | (None, Some(only)) => Some(self.near(only, device_nanoseconds)),
            (None, None) => None,
        }
    }

    /// С одной стороны от времени сверок нет: ход считается точным, а сомнение растёт с расстоянием.
    fn near(&self, sample: &ClockSample, device_nanoseconds: i64) -> Estimate {
        let distance = i128::from(device_nanoseconds) - i128::from(sample.device_nanoseconds);
        Estimate {
            moment: shifted(sample.processor, distance),
            error: error_of(self.doubt(sample, distance)),
        }
    }

    /// Между двумя сверками виден средний ход часов, поэтому расхождение делится по прямой. Настоящий ход
    /// внутри мог меняться, и время могло отойти от прямой, но не дальше, чем позволяет каждая из сверок:
    /// погрешность — расстояние до края, который допускают обе сразу.
    fn between(
        &self,
        earlier: &ClockSample,
        later: &ClockSample,
        device_nanoseconds: i64,
    ) -> Estimate {
        let at = i128::from(device_nanoseconds);
        let from_earlier = at - i128::from(earlier.device_nanoseconds);
        let to_later = i128::from(later.device_nanoseconds) - at;
        let processor = i128::from(later.processor.0) - i128::from(earlier.processor.0);
        // Всё ниже отсчитано от ранней сверки на часах процессора.
        let expected = processor * from_earlier / (from_earlier + to_later);
        let (by_earlier, by_later) = (from_earlier, processor - to_later);
        let (earlier_doubt, later_doubt) = (
            self.doubt(earlier, from_earlier),
            self.doubt(later, to_later),
        );
        let earliest = (by_earlier - earlier_doubt).max(by_later - later_doubt);
        let latest = (by_earlier + earlier_doubt).min(by_later + later_doubt);
        Estimate {
            moment: shifted(earlier.processor, expected),
            error: error_of((latest - expected).max(expected - earliest)),
        }
    }

    /// На сколько наносекунд время может быть неверно на таком расстоянии от сверки, если знать только её.
    fn doubt(&self, sample: &ClockSample, distance: i128) -> i128 {
        let drift = drifted_by_device(self.drift_parts_per_million, distance);
        i128::from(nanoseconds_of(sample.error)) + i128::from(drift)
    }
}

fn error_of(nanoseconds: i128) -> Duration {
    Duration::from_nanos(u64::try_from(nanoseconds.max(0)).unwrap_or(u64::MAX))
}

fn shifted(moment: Moment, nanoseconds: i128) -> Moment {
    let clamped = (i128::from(moment.0) + nanoseconds).clamp(i64::MIN.into(), i64::MAX.into());
    // Зажатое в пределы i64 число в i64 помещается всегда.
    Moment(clamped as i64)
}

/// Сверки всех часов на один момент.
#[derive(Clone, Debug, Default)]
pub struct ClockBook(pub(crate) Vec<ClockHistory>);

impl ClockBook {
    /// Время на часах процессора. `None` — эти часы ни разу не сверяли, и перевод неизвестен.
    pub fn on_processor(&self, stamp: Stamp) -> Option<Estimate> {
        match stamp.clock {
            ClockId::Processor => Some(Estimate {
                moment: Moment(stamp.nanoseconds),
                error: Duration::ZERO,
            }),
            ClockId::Device(id) => self
                .history(id)?
                .comparisons()
                .on_processor(stamp.nanoseconds),
        }
    }

    pub fn history(&self, id: DeviceClockId) -> Option<&ClockHistory> {
        self.0.get(id.index())
    }

    /// Сверки всех часов устройств.
    pub fn histories(&self) -> impl Iterator<Item = (DeviceClockId, &ClockHistory)> {
        let numbered = |(index, history)| Some((DeviceClockId::from_index(index)?, history));
        self.0.iter().enumerate().filter_map(numbered)
    }
}
