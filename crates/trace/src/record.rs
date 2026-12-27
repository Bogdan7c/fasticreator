//! Запись: какой её видит читатель и как она лежит в кольце.
use crate::{
    clock::{ClockId, Moment, Stamp},
    codes::{by_code, named_codes},
    ids::{EventId, Id, ThreadNumber},
    label::Label,
    levels::Subsystem,
    value::{Number, Unit, Value},
};
use std::array;

/// Сколько номеров помещается в запись: причины и предметы вместе. Это форма записи в памяти, а не
/// настройка: больше причин выражают несколькими записями об одном предмете, граф их складывает.
pub(crate) const LINKS: usize = 6;
/// Сколько чисел помещается в запись.
pub(crate) const VALUES: usize = 4;

/// Вместе с отметкой кольца запись занимает 128 байт — две строки кеша.
pub(crate) const WORDS: usize = 5 + LINKS + VALUES;

const WRITTEN: usize = 0;
const AT: usize = 1;
/// Младшая половина — кто писал, старшая — метка его роли.
const WRITER: usize = 2;
/// Младшая половина — метка, старшая — по байту на вид каждого числа.
const LABEL: usize = 3;
/// По байту на вид каждого номера, затем байт вида записи и байт часов.
const KINDS: usize = 4;
const FIRST_LINK: usize = 5;
const FIRST_VALUE: usize = FIRST_LINK + LINKS;

const PHASE_BYTE: usize = LINKS;
const CLOCK_BYTE: usize = LINKS + 1;
/// Старший бит вида записи: часть номеров или чисел не поместилась.
const TRUNCATED: u8 = 0x80;
/// Старшие биты вида номера: это причина или начало отрезка, а не предмет.
const CAUSE: u8 = 0x80;
const OPENING: u8 = 0x40;
/// Старший бит вида числа: дробное.
const REAL: u8 = 0x80;

named_codes! {
    pub enum Phase {
        /// Событие без длительности.
        Instant = "instant",
        /// Начало отрезка.
        Begin = "begin",
        /// Конец отрезка: [`Record::opening`] называет его начало.
        End = "end",
        /// Очередное значение счётчика.
        Counter = "counter",
    }
}

/// Кем номер приходится записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Запись о нём.
    Subject,
    /// Из-за него она появилась.
    Cause,
    /// Начало отрезка, который она закрывает.
    Opening,
}

impl Role {
    const fn code(self) -> u8 {
        match self {
            Self::Subject => 0,
            Self::Cause => CAUSE,
            Self::Opening => OPENING,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code & (CAUSE | OPENING) {
            0 => Self::Subject,
            OPENING => Self::Opening,
            _ => Self::Cause,
        }
    }
}

const fn byte_of(word: u64, byte: usize) -> u8 {
    (word >> (byte * 8)) as u8
}

const fn placed(byte: usize, code: u8) -> u64 {
    (code as u64) << (byte * 8)
}

const fn halves(low: u32, high: u32) -> u64 {
    low as u64 | ((high as u64) << 32)
}

/// Запись, пока её собирают, и ровно в том виде, в каком она ляжет в кольцо: форматировать нечего.
#[derive(Clone, Copy)]
pub struct RawRecord {
    words: [u64; WORDS],
    links: usize,
    values: usize,
    has_own_time: bool,
}

impl RawRecord {
    #[inline]
    pub(crate) fn new(label: &'static Label) -> Self {
        Self::numbered(label.number())
    }

    #[inline]
    fn numbered(label: u32) -> Self {
        let mut words = [0; WORDS];
        words[LABEL] = halves(label, 0);
        Self {
            words,
            links: 0,
            values: 0,
            has_own_time: false,
        }
    }

    #[inline]
    pub(crate) fn set_phase(&mut self, phase: Phase) {
        let without_phase = self.words[KINDS] & !placed(PHASE_BYTE, !TRUNCATED);
        self.words[KINDS] = without_phase | placed(PHASE_BYTE, phase as u8);
    }

    #[inline]
    pub(crate) fn link(&mut self, role: Role, id: Id) {
        if self.links >= LINKS {
            self.mark_truncated();
            return;
        }
        let (kind, number) = id.coded();
        self.words[KINDS] |= placed(self.links, kind | role.code());
        self.words[FIRST_LINK + self.links] = number;
        self.links += 1;
    }

    /// Не всё, что хотели записать, поместилось.
    #[inline]
    pub(crate) fn mark_truncated(&mut self) {
        self.words[KINDS] |= placed(PHASE_BYTE, TRUNCATED);
    }

    #[inline]
    pub(crate) fn value(&mut self, value: Value) {
        if self.values >= VALUES {
            self.mark_truncated();
            return;
        }
        // Единица отсчитывается от одного: ноль значит «числа здесь нет».
        let unit = value.unit as u8 + 1;
        let (code, word) = match value.number {
            Number::Whole(number) => (unit, number as u64),
            Number::Real(number) => (unit | REAL, number.to_bits()),
        };
        self.words[LABEL] |= placed(size_of::<u32>() + self.values, code);
        self.words[FIRST_VALUE + self.values] = word;
        self.values += 1;
    }

    pub(crate) fn set_time(&mut self, stamp: Stamp) {
        let without_clock = self.words[KINDS] & !placed(CLOCK_BYTE, u8::MAX);
        self.words[KINDS] = without_clock | placed(CLOCK_BYTE, stamp.clock.code());
        self.words[AT] = stamp.nanoseconds as u64;
        self.has_own_time = true;
    }

    /// Последнее, что узнаёт запись: кто её кладёт и когда.
    pub(crate) fn seal(
        &mut self,
        writer: ThreadNumber,
        role: Option<&'static Label>,
        written: Moment,
    ) -> &[u64; WORDS] {
        self.words[WRITER] = halves(writer.0, role.map_or(0, Label::number));
        self.words[WRITTEN] = written.nanoseconds() as u64;
        if !self.has_own_time {
            self.words[AT] = written.nanoseconds() as u64;
        }
        &self.words
    }

    /// Конец того же отрезка о тех же предметах. `opening` — `None`, если начало записать было некуда.
    pub(crate) fn closing(&self, opening: Option<EventId>) -> Self {
        let mut end = Self::numbered(self.words[LABEL] as u32);
        end.set_phase(Phase::End);
        // Имя числа — его место, и места у отрезка общие: конец продолжает счёт с того, где закончило начало.
        end.values = self.values;
        // Ссылка на начало стоит первой: место ей есть всегда.
        if let Some(opening) = opening {
            end.link(Role::Opening, opening.into());
        }
        for (role, id) in links(&self.words) {
            if role == Role::Subject {
                end.link(role, id);
            }
        }
        end
    }
}

fn links(words: &[u64; WORDS]) -> impl Iterator<Item = (Role, Id)> {
    (0..LINKS).filter_map(|index| {
        let code = byte_of(words[KINDS], index);
        let id = Id::decoded(code & !(CAUSE | OPENING), words[FIRST_LINK + index])?;
        Some((Role::from_code(code), id))
    })
}

fn value(words: &[u64; WORDS], index: usize) -> Option<Value> {
    let code = byte_of(words[LABEL], size_of::<u32>() + index);
    let unit = by_code(Unit::ALL, (code & !REAL).checked_sub(1)?)?;
    let word = words[FIRST_VALUE + index];
    let number = if code & REAL == 0 {
        Number::Whole(word as i64)
    } else {
        Number::Real(f64::from_bits(word))
    };
    Some(Value { number, unit })
}

pub(crate) fn written_at(words: &[u64; WORDS]) -> Moment {
    Moment::from_nanoseconds(words[WRITTEN] as i64)
}

/// Подменяет время укладки. Нужно снимку, пока он выбирает ближние записи.
pub(crate) fn set_written_at(words: &mut [u64; WORDS], nanoseconds: i64) {
    words[WRITTEN] = nanoseconds as u64;
}

/// Кто положил запись и номер метки его роли.
pub(crate) fn writer_of(words: &[u64; WORDS]) -> (ThreadNumber, u32) {
    let word = words[WRITER];
    (ThreadNumber(word as u32), (word >> 32) as u32)
}

/// Одна прочитанная запись.
#[derive(Clone, Copy, Debug)]
pub struct Record {
    pub id: EventId,
    pub label: &'static Label,
    pub phase: Phase,
    pub thread: ThreadNumber,
    /// Роль потока, если он себя назвал.
    pub role: Option<&'static Label>,
    /// Когда это случилось, по часам источника.
    pub at: Stamp,
    /// Когда запись положена. Время устройства узнают позже самого события, поэтому окна и порядок
    /// записей считаются отсюда.
    pub written: Moment,
    /// Часть номеров или чисел не поместилась: перечень неполон.
    pub is_truncated: bool,
    links: [Option<(Role, Id)>; LINKS],
    values: [Option<Value>; VALUES],
}

impl Record {
    /// Больше номеров в запись не помещается: лишние отмечены в [`is_truncated`](Self::is_truncated).
    pub const MOST_LINKS: usize = LINKS;

    pub fn is(&self, label: &'static Label) -> bool {
        self.label == label
    }

    pub fn subsystem(&self) -> Subsystem {
        self.label.subsystem()
    }

    /// О чём запись.
    pub fn subjects(&self) -> impl Iterator<Item = Id> {
        self.linked(Role::Subject)
    }

    pub fn is_about(&self, subject: impl Into<Id>) -> bool {
        let subject = subject.into();
        self.subjects().any(|id| id == subject)
    }

    /// Почему она появилась: причин бывает несколько.
    pub fn causes(&self) -> impl Iterator<Item = Id> {
        self.linked(Role::Cause)
    }

    /// Начало отрезка, который эта запись закрывает. `None` у [`Phase::End`] — начало не записано: потоку
    /// тогда ещё не досталось кольца.
    pub fn opening(&self) -> Option<EventId> {
        match self.linked(Role::Opening).next() {
            Some(Id::Event(opening)) => Some(opening),
            _ => None,
        }
    }

    pub fn values(&self) -> impl Iterator<Item = Value> {
        self.values.into_iter().flatten()
    }

    /// Числа вместе с местом каждого: по месту им даёт имена [`Label::value_names`]. У конца отрезка первые
    /// места заняты числами начала, поэтому счёт не с нуля.
    pub fn placed_values(&self) -> impl Iterator<Item = (usize, Value)> {
        let placed = |(place, value): (usize, Option<Value>)| Some((place, value?));
        self.values.into_iter().enumerate().filter_map(placed)
    }

    /// Число по имени из [`Label::with_values`]. У отрезка числа делят начало и конец: каждое лежит там, где
    /// его положили.
    pub fn value(&self, name: &str) -> Option<Value> {
        let index = self
            .label
            .value_names()
            .iter()
            .position(|known| *known == name)?;
        self.values.get(index).copied().flatten()
    }

    fn linked(&self, wanted: Role) -> impl Iterator<Item = Id> {
        let of_role = move |(role, id)| (role == wanted).then_some(id);
        self.links.into_iter().flatten().filter_map(of_role)
    }
}

/// Слова обратно в запись. `None` — номер метки или вид незнакомы: целая запись такой не бывает.
pub(crate) fn decode(
    id: EventId,
    words: &[u64; WORDS],
    mut label: impl FnMut(u32) -> Option<&'static Label>,
) -> Option<Record> {
    let phase = byte_of(words[KINDS], PHASE_BYTE);
    let (thread, role) = writer_of(words);
    let mut decoded_links = links(words);
    Some(Record {
        id,
        label: label(words[LABEL] as u32)?,
        phase: by_code(Phase::ALL, phase & !TRUNCATED)?,
        thread,
        role: label(role),
        at: Stamp {
            clock: ClockId::from_code(byte_of(words[KINDS], CLOCK_BYTE)),
            nanoseconds: words[AT] as i64,
        },
        written: written_at(words),
        is_truncated: phase & TRUNCATED != 0,
        links: array::from_fn(|_| decoded_links.next()),
        values: array::from_fn(|index| value(words, index)),
    })
}
