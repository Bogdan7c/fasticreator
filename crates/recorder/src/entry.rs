//! Запись вне журнала. Живая запись держит ссылку на статическую метку своей программы; прочитанная из
//! файла такой ссылки не имеет, поэтому вопросы задают этому виду — одному для памяти, диска и пакета.
use crate::{
    forms::{as_text, by_name, moment, named_kinds},
    settings::Levels,
};
use serde::{Serialize, Serializer, ser::SerializeStruct};
use std::{collections::HashMap, ptr, sync::Arc};
use trace::{
    ClockId, EventId, Id, Label, Level, Linked, Lost, Moment, Number, Phase, Record, Stamp,
    Subsystem, Unit, Value, Whose,
};

/// Метка: что случилось и как называются её числа.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    pub name: String,
    /// `None` — подсистема из более новой версии программы.
    pub subsystem: Option<Subsystem>,
    pub level: Level,
    pub value_names: Vec<String>,
}

impl Kind {
    pub(crate) fn of(label: &Label) -> Self {
        Self {
            name: label.name().to_owned(),
            subsystem: Some(label.subsystem()),
            level: label.level(),
            value_names: label
                .value_names()
                .iter()
                .copied()
                .map(String::from)
                .collect(),
        }
    }
}

/// Кем номер приходится записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    /// Запись о нём.
    Subject(Id),
    /// Из-за него она появилась.
    Cause(Id),
    /// Начало отрезка, который она закрывает.
    Opening(EventId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: EventId,
    pub kind: Arc<Kind>,
    pub phase: Phase,
    /// Номер потока: за время жизни программы не повторяется.
    pub thread: u32,
    /// Кем поток себя назвал.
    pub role: Option<Arc<Kind>>,
    /// Когда это случилось, по часам источника.
    pub at: Stamp,
    /// Когда запись положена: порядок и пределы времени считаются отсюда.
    pub written: Moment,
    /// Часть номеров или чисел не поместилась в запись.
    pub is_truncated: bool,
    pub links: Vec<Link>,
    /// Место числа среди [`Kind::value_names`] и само число.
    pub values: Vec<(usize, Value)>,
}

impl Entry {
    pub fn name(&self) -> &str {
        &self.kind.name
    }

    pub fn subjects(&self) -> impl Iterator<Item = Id> {
        self.links.iter().filter_map(|link| match link {
            Link::Subject(id) => Some(*id),
            Link::Cause(_) | Link::Opening(_) => None,
        })
    }

    pub fn is_about(&self, subject: impl Into<Id>) -> bool {
        let subject = subject.into();
        self.subjects().any(|id| id == subject)
    }

    pub fn causes(&self) -> impl Iterator<Item = Id> {
        self.links.iter().filter_map(|link| match link {
            Link::Cause(id) => Some(*id),
            Link::Subject(_) | Link::Opening(_) => None,
        })
    }

    pub fn opening(&self) -> Option<EventId> {
        self.links.iter().find_map(|link| match link {
            Link::Opening(event) => Some(*event),
            Link::Subject(_) | Link::Cause(_) => None,
        })
    }

    /// Часть предметов или причин не поместилась в запись, и о ком она ещё, узнать нельзя. Если не хватило
    /// места только числам, номера здесь все.
    pub fn misses_links(&self) -> bool {
        self.is_truncated && self.links.len() >= Record::MOST_LINKS
    }

    /// Число по имени из метки.
    pub fn value(&self, name: &str) -> Option<Value> {
        let mut names = self.kind.value_names.iter();
        let place = names.position(|known| known == name)?;
        let mut values = self.values.iter();
        values.find_map(|(at, value)| (*at == place).then_some(*value))
    }
}

impl Linked for Entry {
    fn event(&self) -> EventId {
        self.id
    }

    fn subjects(&self) -> impl Iterator<Item = Id> {
        self.subjects()
    }

    fn causes(&self) -> impl Iterator<Item = Id> {
        self.causes()
    }

    fn opening(&self) -> Option<EventId> {
        self.opening()
    }
}

/// Число ответа: имя, если метка его дала, значение и единица.
#[derive(Serialize)]
struct NamedValue<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(flatten)]
    number: PlainNumber,
    #[serde(with = "by_name")]
    unit: Unit,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum PlainNumber {
    Whole(i64),
    Real(f64),
}

impl Serialize for Entry {
    fn serialize<To: Serializer>(&self, to: To) -> Result<To::Ok, To::Error> {
        let ids = |ids: &mut dyn Iterator<Item = Id>| -> Vec<String> {
            ids.map(|id| id.to_string()).collect()
        };
        let values = self.values.iter().map(|(place, value)| NamedValue {
            name: self.kind.value_names.get(*place).map(String::as_str),
            number: match value.number {
                Number::Whole(number) => PlainNumber::Whole(number),
                Number::Real(number) => PlainNumber::Real(number),
            },
            unit: value.unit,
        });
        let mut fields = to.serialize_struct("Entry", 14)?;
        fields.serialize_field("id", &Id::from(self.id).to_string())?;
        fields.serialize_field("name", &self.kind.name)?;
        fields.serialize_field("subsystem", &self.kind.subsystem.map(Subsystem::name))?;
        fields.serialize_field("level", self.kind.level.name())?;
        fields.serialize_field("phase", self.phase.name())?;
        fields.serialize_field("thread", &self.thread)?;
        fields.serialize_field("role", &self.role.as_ref().map(|role| &role.name))?;
        fields.serialize_field("clock", &self.at.clock.code())?;
        fields.serialize_field("at_ns", &self.at.nanoseconds)?;
        fields.serialize_field("written_ns", &self.written.nanoseconds())?;
        fields.serialize_field("truncated", &self.is_truncated)?;
        fields.serialize_field("about", &ids(&mut self.subjects()))?;
        let opening = self.opening().map(Id::from);
        fields.serialize_field(
            "causes",
            &ids(&mut opening.into_iter().chain(self.causes())),
        )?;
        fields.serialize_field("values", &values.collect::<Vec<_>>())?;
        fields.end()
    }
}

named_kinds! {
    /// Почему записи нет.
    pub enum LossReason {
        /// Вытеснена новыми до того, как её прочитали.
        Displaced = "displaced",
        /// Поток застигнут посреди записи.
        BeingWritten = "being_written",
        /// Потоку не досталось кольца.
        NoRing = "no_ring",
        /// Не уместилась в память фрагмента.
        OverMemory = "over_memory",
        /// Диск не успевал, и очередь к нему была полна.
        QueueFull = "queue_full",
        /// Диск отказал.
        StorageFailed = "storage_failed",
        /// Квота занята тем, что удалять нельзя.
        QuotaReached = "quota_reached",
        /// Место в файле испорчено.
        Damaged = "damaged",
        /// Файл оборван: сколько было после обрыва, узнать нельзя.
        CutOff = "cut_off",
        /// Файла здесь нет: его удалили по квоте или сроку, или запуск писал тогда в другую папку.
        Removed = "removed",
        /// Приёмник в это время не писал: был выключен или остановился.
        NotRecorded = "not_recorded",
        /// Папку журнала занимала другая программа.
        FolderBusy = "folder_busy",
        /// Читающий попросил не больше стольких записей.
        ReadLimit = "read_limit",
    }
}

impl LossReason {
    /// Пропала ли целая глава по дороге на диск. В остальных случаях глава об этом времени либо дошла и сама говорит, чего в ней недостаёт,
    /// либо не дошла по вине читающего или уже лежащего файла.
    pub(crate) fn is_of_a_chapter_kept_off_the_disk(self) -> bool {
        match self {
            Self::QueueFull | Self::StorageFailed | Self::QuotaReached | Self::FolderBusy => true,
            Self::Displaced
            | Self::BeingWritten
            | Self::NoRing
            | Self::OverMemory
            | Self::Damaged
            | Self::CutOff
            | Self::Removed
            | Self::NotRecorded
            | Self::ReadLimit => false,
        }
    }
}

/// Сколько записей не дошло.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LostRecords {
    Exactly(u64),
    AtMost(u64),
    Unknown,
}

impl From<Lost> for LostRecords {
    fn from(lost: Lost) -> Self {
        match lost {
            Lost::Exactly(records) => Self::Exactly(records),
            Lost::AtMost(records) => Self::AtMost(records),
        }
    }
}

/// Чьи записи потеряны.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LostBy {
    Thread(u32),
    /// Имени не сохранилось или потеря задела многих.
    Many,
}

/// Время, оба края включены.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Period {
    #[serde(rename = "from_ns", with = "moment")]
    pub from: Moment,
    #[serde(rename = "to_ns", with = "moment")]
    pub to: Moment,
}

impl Period {
    pub const ALWAYS: Self = Self {
        from: Moment::from_nanoseconds(i64::MIN),
        to: Moment::from_nanoseconds(i64::MAX),
    };

    pub fn contains(self, moment: Moment) -> bool {
        (self.from..=self.to).contains(&moment)
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.from <= other.to && other.from <= self.to
    }

    /// Общая часть. `None` — общего времени нет.
    #[must_use]
    pub fn common(self, other: Self) -> Option<Self> {
        self.overlaps(other).then(|| Self {
            from: self.from.max(other.from),
            to: self.to.min(other.to),
        })
    }

    #[must_use]
    pub fn joined(self, other: Self) -> Self {
        Self {
            from: self.from.min(other.from),
            to: self.to.max(other.to),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Loss {
    pub by: LostBy,
    /// Роль потока, если он себя назвал.
    pub role: Option<String>,
    pub reason: LossReason,
    pub records: LostRecords,
    /// Потеря случилась где-то здесь.
    pub during: Period,
}

impl Loss {
    pub(crate) fn of(loss: &trace::Loss, during: Period) -> Self {
        Self {
            by: match loss.whose {
                Whose::Thread(thread) => LostBy::Thread(thread.number()),
                Whose::Forgotten => LostBy::Many,
            },
            role: loss.role.map(|role| role.name().to_owned()),
            reason: match loss.reason {
                trace::LossReason::Displaced => LossReason::Displaced,
                trace::LossReason::BeingWritten => LossReason::BeingWritten,
                trace::LossReason::NoRing => LossReason::NoRing,
                trace::LossReason::OverMemory => LossReason::OverMemory,
            },
            records: loss.records.into(),
            during,
        }
    }

    /// Потеря самого рекордера, а не одного потока.
    pub(crate) fn of_many(reason: LossReason, records: LostRecords, during: Period) -> Self {
        Self {
            by: LostBy::Many,
            role: None,
            reason,
            records,
            during,
        }
    }

    /// Приёмнику были нужны не все потерянные записи, а какие именно — уже не узнать.
    pub(crate) fn weakened(mut self) -> Self {
        if let LostRecords::Exactly(records) = self.records {
            self.records = LostRecords::AtMost(records);
        }
        self
    }
}

/// Переводит живые записи. Метку переписывает один раз, дальше отдаёт ту же копию.
#[derive(Default)]
pub(crate) struct Kinds(HashMap<usize, Arc<Kind>>);

impl Kinds {
    pub fn entry(&mut self, record: &Record) -> Entry {
        let opening = record.opening().map(Link::Opening);
        let subjects = record.subjects().map(Link::Subject);
        let causes = record.causes().map(Link::Cause);
        Entry {
            id: record.id,
            kind: self.kind(record.label),
            phase: record.phase,
            thread: record.thread.number(),
            role: record.role.map(|role| self.kind(role)),
            at: record.at,
            written: record.written,
            is_truncated: record.is_truncated,
            links: opening.into_iter().chain(subjects).chain(causes).collect(),
            values: record.placed_values().collect(),
        }
    }

    /// Метки статические, поэтому адрес у каждой свой и навсегда.
    fn kind(&mut self, label: &'static Label) -> Arc<Kind> {
        let address = ptr::from_ref(label).addr();
        let known = self.0.entry(address);
        known.or_insert_with(|| Arc::new(Kind::of(label))).clone()
    }
}

/// Нужна ли запись приёмнику с такими уровнями.
pub(crate) fn is_wanted(levels: &Levels, record: &Record) -> bool {
    levels.admits(record.label)
}

/// Время на часах процессора и на сколько оно может быть неверно в каждую сторону.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ProcessorTime {
    #[serde(rename = "at_ns", with = "moment")]
    pub at: Moment,
    pub error_ns: u64,
}

/// Номер, каким он пишется в ответах и описи: `frame:5`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct IdText(#[serde(with = "as_text")] pub Id);

/// Часы устройства и их сверки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub id: ClockId,
    pub name: String,
    pub drift_parts_per_million: u32,
    pub samples: Vec<trace::ClockSample>,
}
