//! Что заставляет закрепить фрагмент: просьба человека или признак беды в самих записях.
use crate::{
    forms::{moment, named_kinds},
    fragments::FragmentId,
    settings::{LengthTrigger, Triggers},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicI64, AtomicU64, Ordering},
};
use trace::{EventId, Label, Moment, Number, Phase, Record, Stamp, Subsystem, Unit, Value};

named_kinds! {
    pub enum TriggerKind {
        Manual = "manual",
        Error = "error",
        LongFrame = "long_frame",
        /// Картинка и звук разошлись.
        Desynchronization = "desynchronization",
        MemoryShortage = "memory_shortage",
        /// Пропала видеокарта или звуковой выход.
        DeviceLost = "device_lost",
    }
}

/// Насколько беда тяжела. Когда места под фрагменты нет, лёгкая тяжёлую не вытесняет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Severity {
    /// Подтормаживание: бывает по многу раз за день.
    Passing,
    Failure,
    /// Дальше работать может быть уже нечему.
    Fatal,
    /// Просьбу человека взвешивать не нам.
    Asked,
}

impl TriggerKind {
    pub(crate) const fn severity(self) -> Severity {
        match self {
            Self::LongFrame | Self::Desynchronization => Severity::Passing,
            Self::Error => Severity::Failure,
            Self::MemoryShortage | Self::DeviceLost => Severity::Fatal,
            Self::Manual => Severity::Asked,
        }
    }
}

/// Сработавший триггер.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fired {
    pub kind: TriggerKind,
    #[serde(rename = "at_ns", with = "moment")]
    pub at: Moment,
}

/// Закреплённый только что фрагмент и то, что его завело.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub fragment: FragmentId,
    pub fired: Fired,
    pub captures: WhoCaptures,
}

/// Кому снимать закреплённый миг.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhoCaptures {
    /// Слушателю, если настройки велят снимать при такой беде.
    TheListener,
    /// Тому, кто закрепил: он снимает сам и по-своему, и вторая съёмка того же мига ему помешала бы.
    WhoeverPinned,
}

/// Как по записи понять, насколько плохо дело.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// Сама запись и есть беда: порог не нужен.
    Occurrence,
    /// Число с этим именем: длительность — для кадра и рассинхрона, доля — для памяти.
    Value(&'static str),
    /// Длина отрезка от его начала до конца.
    SpanLength,
}

/// Какая метка о какой беде говорит. Метки объявляют слои программы, крейт их не знает: таблицу приносит
/// владелец журнала.
#[derive(Clone, Copy, Debug)]
pub struct Signal {
    pub kind: TriggerKind,
    pub label: &'static Label,
    pub reading: Reading,
}

/// Под этими именами потоки рекордера видны в журнале. Сами они событий не пишут, но хранилище, которое
/// принёс вызывающий, может: такие записи не считаются бедой и не заводят новую запись на диск, иначе
/// журнал кормил бы сам себя.
pub(crate) static COLLECTOR: Label = Label::thread(Subsystem::Tools, "recorder.collector");
pub(crate) static DISK_WRITER: Label = Label::thread(Subsystem::Tools, "recorder.disk");

pub(crate) fn is_own(record: &Record) -> bool {
    record
        .role
        .is_some_and(|role| *role == COLLECTOR || *role == DISK_WRITER)
}

/// Отрезков, которые ждут конца, помнится не больше: потерянный конец не должен копиться вечно.
const MOST_OPEN_SPANS: usize = 4096;

/// Ищет беду в потоке записей.
pub(crate) struct Watch {
    signals: Vec<Signal>,
    /// Начала отрезков, длина которых решает.
    open: HashMap<EventId, Stamp>,
}

impl Watch {
    pub fn new(signals: Vec<Signal>) -> Self {
        Self {
            signals,
            open: HashMap::new(),
        }
    }

    pub fn judge(&mut self, record: &Record, settings: &Triggers) -> Option<Fired> {
        let open = &mut self.open;
        let mut signals = self.signals.iter();
        let fired = signals
            .find(|signal| record.is(signal.label) && is_bad(signal, record, settings, open))?;
        Some(Fired {
            kind: fired.kind,
            at: record.written,
        })
    }

    /// Следить не за чем: ни один признак не включён.
    pub fn is_idle(&self, settings: &Triggers) -> bool {
        let mut signals = self.signals.iter();
        !signals.any(|signal| settings.is_enabled(signal.kind))
    }
}

impl Triggers {
    pub(crate) fn is_enabled(&self, kind: TriggerKind) -> bool {
        match kind {
            TriggerKind::Manual => true,
            TriggerKind::Error => self.error.enabled,
            TriggerKind::LongFrame => self.long_frame.enabled,
            TriggerKind::Desynchronization => self.desynchronization.enabled,
            TriggerKind::MemoryShortage => self.memory_shortage.enabled,
            TriggerKind::DeviceLost => self.device_lost.enabled,
        }
    }
}

fn is_bad(
    signal: &Signal,
    record: &Record,
    settings: &Triggers,
    open: &mut HashMap<EventId, Stamp>,
) -> bool {
    if !settings.is_enabled(signal.kind) {
        return false;
    }
    let value = match signal.reading {
        // Беда случилась один раз, хотя у отрезка о ней две записи.
        Reading::Occurrence => return record.phase != Phase::End,
        Reading::Value(name) => record.value(name),
        Reading::SpanLength => span_length(record, open),
    };
    let Some(value) = value else {
        return false;
    };
    match signal.kind {
        TriggerKind::LongFrame => is_long(value, settings.long_frame),
        TriggerKind::Desynchronization => is_long(value, settings.desynchronization),
        TriggerKind::MemoryShortage => {
            let share = match value.number {
                Number::Real(share) => share,
                Number::Whole(share) => share as f64,
            };
            let threshold = f64::from(settings.memory_shortage.over_percent) / 100.0;
            value.unit == Unit::Ratio && share >= threshold
        }
        // Порога у этих нет: раз число пришло, беда есть.
        TriggerKind::Manual | TriggerKind::Error | TriggerKind::DeviceLost => true,
    }
}

/// Рассинхрон бывает в обе стороны, поэтому знак не важен.
fn is_long(value: Value, trigger: LengthTrigger) -> bool {
    let (Number::Whole(length), Unit::Nanoseconds) = (value.number, value.unit) else {
        return false;
    };
    u128::from(length.unsigned_abs()) >= trigger.over.as_nanos()
}

fn span_length(record: &Record, open: &mut HashMap<EventId, Stamp>) -> Option<Value> {
    match record.phase {
        Phase::Begin => {
            if open.len() >= MOST_OPEN_SPANS {
                open.clear();
            }
            open.insert(record.id, record.at);
            None
        }
        Phase::End => {
            let began = open.remove(&record.opening()?)?;
            // Разные часы без сверок не вычитаются.
            (began.clock == record.at.clock).then(|| {
                let length = record.at.nanoseconds.saturating_sub(began.nanoseconds);
                Value::new(Number::Whole(length), Unit::Nanoseconds)
            })
        }
        Phase::Instant | Phase::Counter => None,
    }
}

const NOT_ASKED: i64 = i64::MIN;

/// Просьбы закрепить фрагмент из любого потока, в том числе из потока картинки: одна запись в атомик, без
/// замков и ожидания. Несколько просьб до ближайшего прохода сливаются в первую, остальные посчитаны.
pub(crate) struct Requests {
    /// По видам: момент первой необслуженной просьбы.
    asked: Vec<AtomicI64>,
    merged: AtomicU64,
}

impl Requests {
    pub fn new() -> Self {
        let none = |_| AtomicI64::new(NOT_ASKED);
        Self {
            asked: TriggerKind::ALL.iter().map(none).collect(),
            merged: AtomicU64::new(0),
        }
    }

    pub fn ask(&self, fired: Fired) {
        let place = &self.asked[fired.kind as usize];
        let is_first = place.compare_exchange(
            NOT_ASKED,
            fired.at.nanoseconds(),
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
        if is_first.is_err() {
            self.merged.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn take(&self) -> Vec<Fired> {
        let asked = TriggerKind::ALL.iter().zip(&self.asked);
        let taken = asked.filter_map(|(kind, place)| {
            let at = place.swap(NOT_ASKED, Ordering::Relaxed);
            (at != NOT_ASKED).then(|| Fired {
                kind: *kind,
                at: Moment::from_nanoseconds(at),
            })
        });
        taken.collect()
    }

    pub fn merged(&self) -> u64 {
        self.merged.load(Ordering::Relaxed)
    }
}
