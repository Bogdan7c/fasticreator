//! Содержимое блоков журнала. Глава понятна сама по себе: метки, уровни и сверки часов лежат в ней же,
//! поэтому пропажа соседней главы не мешает её читать.
use crate::{
    entry::{Clock, Entry, Kind, Link, Loss, LossReason, LostBy, LostRecords, Period},
    forms::Named,
    settings::Levels,
    trigger::{Fired, TriggerKind},
    wire::{Input, Malformed, put_length, put_number, put_signed, put_text},
};
use std::{collections::HashMap, sync::Arc, time::Duration};
use trace::{
    ClockId, ClockSample, EventId, Id, Level, Moment, Number, Phase, Stamp, Subsystem, Unit, Value,
};

/// Чей это файл: первый блок каждого.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// Одно и то же мгновение на часах журнала и на настенных часах: по нему записям возвращают дату.
    pub moment: Moment,
    pub unix_milliseconds: i64,
}

impl Opening {
    /// Дата этого момента: миллисекунды от 1970 года.
    pub fn unix_milliseconds_of(self, moment: Moment) -> i64 {
        let passed = moment.nanoseconds() - self.moment.nanoseconds();
        self.unix_milliseconds + passed / 1_000_000
    }

    pub fn encoded(self) -> Vec<u8> {
        let mut to = Vec::new();
        put_signed(&mut to, self.moment.nanoseconds());
        put_signed(&mut to, self.unix_milliseconds);
        to
    }

    pub fn decoded(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut input = Input::new(bytes);
        Ok(Self {
            moment: moment(&mut input)?,
            unix_milliseconds: input.signed()?,
        })
    }
}

/// О чём глава, если сами записи из неё не нужны.
pub(crate) struct Gist {
    pub period: Period,
    /// О своём времени она говорит только, что главы о нём на диск не попали. Другое дело глава без записей, которая дошла сама: она ручается,
    /// что ничего не случилось или что записи вытеснило ещё из памяти.
    pub is_only_loss: bool,
}

pub(crate) fn gist_of(chapter: &[u8]) -> Result<Gist, Malformed> {
    let mut input = Input::new(chapter);
    let head = Head::decoded(&mut input)?;
    let has_entries = input.number()? > 0;
    let mut reasons = head.losses.iter().map(|loss| loss.reason);
    let is_about_lost_chapters =
        !head.losses.is_empty() && reasons.all(LossReason::is_of_a_chapter_kept_off_the_disk);
    Ok(Gist {
        period: head.period,
        is_only_loss: is_about_lost_chapters && head.fired.is_empty() && !has_entries,
    })
}

/// Записи за короткое время и всё, что нужно, чтобы их понять.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chapter {
    pub period: Period,
    pub levels: Levels,
    pub losses: Vec<Loss>,
    pub fired: Vec<Fired>,
    pub clocks: Vec<Clock>,
    pub entries: Vec<Entry>,
}

/// Таблица меток главы: запись называет место в ней.
#[derive(Default)]
struct KindTable {
    kinds: Vec<Arc<Kind>>,
    places: HashMap<usize, usize>,
}

impl KindTable {
    /// Копия `Arc` лежит в таблице, поэтому адрес не достанется другой метке, пока таблица жива.
    fn place(&mut self, kind: &Arc<Kind>) -> usize {
        let kinds = &mut self.kinds;
        let address = Arc::as_ptr(kind).addr();
        *self.places.entry(address).or_insert_with(|| {
            kinds.push(kind.clone());
            kinds.len() - 1
        })
    }
}

/// Глава, пока её собирают. Записи сразу лежат байтами: главу держит не число записей, а размер.
#[derive(Default)]
pub(crate) struct ChapterWriter {
    kinds: KindTable,
    entries: Vec<u8>,
    entries_count: u64,
    previous: Previous,
    losses: Vec<Loss>,
    fired: Vec<Fired>,
}

/// Соседние записи похожи, поэтому хранится разница с прошлой.
#[derive(Clone, Copy, Default)]
struct Previous {
    id: u64,
    written: i64,
}

const PHASE_BITS: u8 = 0b11;
const TRUNCATED: u8 = 1 << 2;
const HAS_ROLE: u8 = 1 << 3;
/// Время события — то же, что время записи.
const TIMED_WHEN_WRITTEN: u8 = 1 << 4;

const SUBJECT: u8 = 0;
const CAUSE: u8 = 0x40;
const OPENING: u8 = 0x80;
const LINK_ROLE: u8 = CAUSE | OPENING;

const REAL: u8 = 0x80;

impl ChapterWriter {
    pub fn is_empty(&self) -> bool {
        self.entries_count == 0 && self.losses.is_empty() && self.fired.is_empty()
    }

    pub fn entries(&self) -> u64 {
        self.entries_count
    }

    /// Сколько уже набралось, без таблицы меток: она растёт только с новыми метками.
    pub fn bytes(&self) -> usize {
        self.entries.len()
    }

    pub fn lose(&mut self, loss: Loss) {
        self.losses.push(loss);
    }

    pub fn fire(&mut self, fired: Fired) {
        self.fired.push(fired);
    }

    pub fn add(&mut self, entry: &Entry) {
        let kind = self.kinds.place(&entry.kind);
        let role = entry.role.as_ref().map(|role| self.kinds.place(role));
        let to = &mut self.entries;
        let id = entry.id.number();
        let written = entry.written.nanoseconds();
        let is_timed_when_written = entry.at == Stamp::from(entry.written);
        let mut flags = phase_code(entry.phase);
        for (is_set, flag) in [
            (entry.is_truncated, TRUNCATED),
            (role.is_some(), HAS_ROLE),
            (is_timed_when_written, TIMED_WHEN_WRITTEN),
        ] {
            if is_set {
                flags |= flag;
            }
        }
        to.push(flags);
        put_signed(to, id.wrapping_sub(self.previous.id) as i64);
        put_length(to, kind);
        put_number(to, entry.thread.into());
        if let Some(role) = role {
            put_length(to, role);
        }
        put_signed(to, written.wrapping_sub(self.previous.written));
        if !is_timed_when_written {
            to.push(entry.at.clock.code());
            put_signed(to, entry.at.nanoseconds.wrapping_sub(written));
        }
        put_length(to, entry.links.len());
        for link in &entry.links {
            put_link(to, *link, id);
        }
        put_length(to, entry.values.len());
        for (place, value) in &entry.values {
            put_length(to, *place);
            put_value(to, *value);
        }
        self.previous = Previous { id, written };
        self.entries_count += 1;
    }

    /// Готовая глава. Писатель снова пуст.
    pub fn finish(&mut self, period: Period, levels: &Levels, clocks: &[Clock]) -> Vec<u8> {
        let written = std::mem::take(self);
        let mut to = Vec::with_capacity(written.entries.len() + 1024);
        put_period(&mut to, period);
        put_levels(&mut to, levels);
        put_list(&mut to, &written.losses, put_loss);
        put_list(&mut to, &written.fired, |to, fired| {
            put_text(to, fired.kind.name());
            put_signed(to, fired.at.nanoseconds());
        });
        put_list(&mut to, clocks, put_clock);
        put_list(&mut to, &written.kinds.kinds, |to, kind| put_kind(to, kind));
        put_number(&mut to, written.entries_count);
        to.extend_from_slice(&written.entries);
        to
    }
}

/// Всё, что в главе стоит до самих записей.
struct Head {
    period: Period,
    levels: Levels,
    losses: Vec<Loss>,
    fired: Vec<Fired>,
    clocks: Vec<Clock>,
    kinds: Vec<Arc<Kind>>,
}

impl Head {
    fn decoded(input: &mut Input) -> Result<Self, Malformed> {
        Ok(Self {
            period: period(input)?,
            levels: levels(input)?,
            losses: input.list(loss)?,
            fired: input.list(|input| {
                Ok(Fired {
                    kind: named::<TriggerKind>(input)?,
                    at: moment(input)?,
                })
            })?,
            clocks: input.list(clock)?,
            kinds: input.list(kind)?,
        })
    }
}

impl Chapter {
    pub fn decoded(bytes: &[u8]) -> Result<Self, Malformed> {
        let mut input = Input::new(bytes);
        let head = Head::decoded(&mut input)?;
        let mut previous = Previous::default();
        let entries = input.list(|input| entry(input, &head.kinds, &mut previous))?;
        if !input.is_empty() {
            return Err(Malformed("лишние байты в конце главы"));
        }
        Ok(Self {
            period: head.period,
            levels: head.levels,
            losses: head.losses,
            fired: head.fired,
            clocks: head.clocks,
            entries,
        })
    }
}

fn put_list<Part>(to: &mut Vec<u8>, parts: &[Part], mut put: impl FnMut(&mut Vec<u8>, &Part)) {
    put_length(to, parts.len());
    for part in parts {
        put(to, part);
    }
}

fn named<Kind: Named>(input: &mut Input) -> Result<Kind, Malformed> {
    Kind::named(input.text()?).ok_or(Malformed("незнакомое имя"))
}

fn moment(input: &mut Input) -> Result<Moment, Malformed> {
    input.signed().map(Moment::from_nanoseconds)
}

fn put_period(to: &mut Vec<u8>, period: Period) {
    put_signed(to, period.from.nanoseconds());
    put_signed(to, period.to.nanoseconds());
}

fn period(input: &mut Input) -> Result<Period, Malformed> {
    Ok(Period {
        from: moment(input)?,
        to: moment(input)?,
    })
}

fn put_levels(to: &mut Vec<u8>, levels: &Levels) {
    put_list(to, Subsystem::ALL, |to, subsystem| {
        put_text(to, subsystem.name());
        put_text(to, levels.of(*subsystem).name());
    });
}

fn levels(input: &mut Input) -> Result<Levels, Malformed> {
    let mut levels = Levels::everywhere(Level::Off);
    input.list(|input| {
        let subsystem = Subsystem::named(input.text()?);
        let level = named(input)?;
        // Подсистемы новой версии здесь назвать нечем, а записи о ней всё равно прочитаются.
        if let Some(subsystem) = subsystem {
            levels.set(subsystem, level);
        }
        Ok(())
    })?;
    Ok(levels)
}

fn put_loss(to: &mut Vec<u8>, loss: &Loss) {
    // Ноль — «неизвестно чьи»: номера потоков начинаются с единицы.
    put_number(
        to,
        match loss.by {
            LostBy::Thread(thread) => thread.into(),
            LostBy::Many => 0,
        },
    );
    put_text(to, loss.role.as_deref().unwrap_or_default());
    put_text(to, loss.reason.name());
    let (code, records) = match loss.records {
        LostRecords::Unknown => (0, 0),
        LostRecords::Exactly(records) => (1, records),
        LostRecords::AtMost(records) => (2, records),
    };
    to.push(code);
    put_number(to, records);
    put_period(to, loss.during);
}

fn loss(input: &mut Input) -> Result<Loss, Malformed> {
    let by = match input.small()? {
        0 => LostBy::Many,
        thread => LostBy::Thread(thread),
    };
    let role = Some(input.text()?).filter(|role| !role.is_empty());
    let reason = named::<LossReason>(input)?;
    let (code, records) = (input.byte()?, input.number()?);
    Ok(Loss {
        by,
        role: role.map(str::to_owned),
        reason,
        records: match code {
            0 => LostRecords::Unknown,
            1 => LostRecords::Exactly(records),
            2 => LostRecords::AtMost(records),
            _ => return Err(Malformed("незнакомый вид потери")),
        },
        during: period(input)?,
    })
}

fn put_clock(to: &mut Vec<u8>, clock: &Clock) {
    to.push(clock.id.code());
    put_text(to, &clock.name);
    put_number(to, clock.drift_parts_per_million.into());
    put_list(to, &clock.samples, |to, sample| {
        put_signed(to, sample.device_nanoseconds);
        put_signed(to, sample.processor.nanoseconds());
        put_number(
            to,
            u64::try_from(sample.error.as_nanos()).unwrap_or(u64::MAX),
        );
    });
}

fn clock(input: &mut Input) -> Result<Clock, Malformed> {
    Ok(Clock {
        id: ClockId::from_code(input.byte()?),
        name: input.text()?.to_owned(),
        drift_parts_per_million: input.small()?,
        samples: input.list(|input| {
            Ok(ClockSample {
                device_nanoseconds: input.signed()?,
                processor: moment(input)?,
                error: Duration::from_nanos(input.number()?),
            })
        })?,
    })
}

fn put_kind(to: &mut Vec<u8>, kind: &Kind) {
    put_text(to, &kind.name);
    put_text(to, kind.subsystem.map_or("", Subsystem::name));
    put_text(to, kind.level.name());
    put_list(to, &kind.value_names, |to, name| put_text(to, name));
}

fn kind(input: &mut Input) -> Result<Arc<Kind>, Malformed> {
    Ok(Arc::new(Kind {
        name: input.text()?.to_owned(),
        subsystem: Subsystem::named(input.text()?),
        level: named(input)?,
        value_names: input.list(|input| input.text().map(str::to_owned))?,
    }))
}

fn entry(
    input: &mut Input,
    kinds: &[Arc<Kind>],
    previous: &mut Previous,
) -> Result<Entry, Malformed> {
    let known = |place: usize| {
        let kind = kinds.get(place).cloned();
        kind.ok_or(Malformed("метки с таким местом нет"))
    };
    let flags = input.byte()?;
    let id = previous.id.wrapping_add(input.signed()? as u64);
    let kind = known(input.small()?)?;
    let thread = input.small()?;
    let role = if flags & HAS_ROLE == 0 {
        None
    } else {
        Some(known(input.small()?)?)
    };
    let nanoseconds = previous.written.wrapping_add(input.signed()?);
    let written = Moment::from_nanoseconds(nanoseconds);
    let at = if flags & TIMED_WHEN_WRITTEN == 0 {
        Stamp {
            clock: ClockId::from_code(input.byte()?),
            nanoseconds: nanoseconds.wrapping_add(input.signed()?),
        }
    } else {
        written.into()
    };
    let links = input.list(|input| link(input, id))?;
    let values = input.list(|input| Ok((input.small()?, value(input)?)))?;
    *previous = Previous {
        id,
        written: nanoseconds,
    };
    Ok(Entry {
        id: EventId::new(id),
        kind,
        phase: phase(flags & PHASE_BITS),
        thread,
        role,
        at,
        written,
        is_truncated: flags & TRUNCATED != 0,
        links,
        values,
    })
}

/// Ссылка на запись хранится разницей: обычно это сосед по кольцу.
fn put_link(to: &mut Vec<u8>, link: Link, from: u64) {
    let (role, id) = match link {
        Link::Subject(id) => (SUBJECT, id),
        Link::Cause(id) => (CAUSE, id),
        Link::Opening(event) => (OPENING, event.into()),
    };
    let (kind, number) = id.coded();
    to.push(kind | role);
    match id {
        Id::Event(_) => put_signed(to, number.wrapping_sub(from) as i64),
        _ => put_number(to, number),
    }
}

fn link(input: &mut Input, from: u64) -> Result<Link, Malformed> {
    let code = input.byte()?;
    let (role, kind) = (code & LINK_ROLE, code & !LINK_ROLE);
    let unknown = Malformed("незнакомый вид номера");
    let probe = Id::decoded(kind, 0).ok_or(unknown)?;
    let number = match probe {
        Id::Event(_) => from.wrapping_add(input.signed()? as u64),
        _ => input.number()?,
    };
    let id = Id::decoded(kind, number).ok_or(unknown)?;
    match (role, id) {
        (SUBJECT, id) => Ok(Link::Subject(id)),
        (CAUSE, id) => Ok(Link::Cause(id)),
        (OPENING, Id::Event(event)) => Ok(Link::Opening(event)),
        _ => Err(Malformed("отрезок открыт не записью")),
    }
}

fn put_value(to: &mut Vec<u8>, value: Value) {
    let unit = unit_code(value.unit);
    match value.number {
        Number::Whole(number) => {
            to.push(unit);
            put_signed(to, number);
        }
        Number::Real(number) => {
            to.push(unit | REAL);
            put_number(to, number.to_bits());
        }
    }
}

fn value(input: &mut Input) -> Result<Value, Malformed> {
    let code = input.byte()?;
    let unit = unit(code & !REAL).ok_or(Malformed("незнакомая единица"))?;
    let number = if code & REAL == 0 {
        Number::Whole(input.signed()?)
    } else {
        Number::Real(f64::from_bits(input.number()?))
    };
    Ok(Value { number, unit })
}

// Байты единиц и видов записи принадлежат формату файла и от порядка строк в `trace` не зависят.

const fn unit_code(unit: Unit) -> u8 {
    match unit {
        Unit::Count => 1,
        Unit::Nanoseconds => 2,
        Unit::Bytes => 3,
        Unit::AudioFrames => 4,
        Unit::Pixels => 5,
        Unit::Ratio => 6,
        Unit::Hertz => 7,
        Unit::Ticks => 8,
        Unit::Code => 9,
    }
}

fn unit(code: u8) -> Option<Unit> {
    let mut units = Unit::ALL.iter().copied();
    units.find(|unit| unit_code(*unit) == code)
}

const fn phase_code(phase: Phase) -> u8 {
    match phase {
        Phase::Instant => 0,
        Phase::Begin => 1,
        Phase::End => 2,
        Phase::Counter => 3,
    }
}

const fn phase(code: u8) -> Phase {
    match code {
        0 => Phase::Instant,
        1 => Phase::Begin,
        2 => Phase::End,
        _ => Phase::Counter,
    }
}
