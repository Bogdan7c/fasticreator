//! Метка записи: в кольце лежит её номер, а имя, подсистема и смысл чисел — в статической памяти.
use crate::{
    levels::{Level, Subsystem},
    record::VALUES,
};
use std::{
    fmt, ptr,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

/// Номер, пока метка не попала в общий список. Настоящие начинаются с единицы.
const UNLISTED: u32 = 0;

/// Начало общего списка меток. Каждая метка держит ссылку на следующую, поэтому список растёт без
/// выделений памяти и без предела.
static FIRST: OnceLock<&'static Label> = OnceLock::new();

/// Что случилось. Объявляется один раз рядом с кодом, который о нём пишет:
///
/// ```
/// use trace::{Label, Level, Subsystem};
///
/// static OPEN: Label = Label::new(Subsystem::Decoding, Level::Telemetry, "decoding.open")
///     .with_values(&["packets", "read"]);
/// ```
pub struct Label {
    name: &'static str,
    subsystem: Subsystem,
    level: Level,
    value_names: &'static [&'static str],
    number: AtomicU32,
    next: OnceLock<&'static Label>,
}

impl Label {
    /// `level` — с какого уровня подсистемы метка пишется.
    pub const fn new(subsystem: Subsystem, level: Level, name: &'static str) -> Self {
        // У статической метки проверка срабатывает при сборке.
        assert!(
            !matches!(level, Level::Off),
            "метка с уровнем Off не записалась бы никогда"
        );
        Self {
            name,
            subsystem,
            level,
            value_names: &[],
            number: AtomicU32::new(UNLISTED),
            next: OnceLock::new(),
        }
    }

    /// Роль потока: под этим именем его записи видны в журнале.
    pub const fn thread(subsystem: Subsystem, name: &'static str) -> Self {
        Self::new(subsystem, Level::Events, name)
    }

    /// Имена чисел в том порядке, в каком их кладут. У отрезка места общие: сначала числа начала, за ними
    /// числа конца. Число, для которого места нет, отмечено в [`Record::is_truncated`](crate::Record).
    pub const fn with_values(mut self, names: &'static [&'static str]) -> Self {
        // У статической метки проверка срабатывает при сборке.
        assert!(
            names.len() <= VALUES,
            "имён больше, чем чисел помещается в запись"
        );
        self.value_names = names;
        self
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn subsystem(&self) -> Subsystem {
        self.subsystem
    }

    pub const fn level(&self) -> Level {
        self.level
    }

    pub const fn value_names(&self) -> &'static [&'static str] {
        self.value_names
    }

    /// Номер в общем списке. Acquire в паре с Release из `enlist`: кто узнал номер, тот увидит и метку.
    #[inline]
    pub(crate) fn number(&'static self) -> u32 {
        match self.number.load(Ordering::Acquire) {
            UNLISTED => self.enlist(),
            number => number,
        }
    }

    /// Список только растёт, а проход всегда идёт с начала, поэтому два потока, встретившиеся на одной
    /// метке, получат один номер: второй найдёт её уже стоящей.
    #[cold]
    fn enlist(&'static self) -> u32 {
        let mut place = &FIRST;
        let mut number = UNLISTED + 1;
        loop {
            let occupant: &'static Label = place.get_or_init(|| self);
            if ptr::eq(occupant, self) {
                self.number.store(number, Ordering::Release);
                return number;
            }
            place = &occupant.next;
            number += 1;
        }
    }
}

impl PartialEq for Label {
    fn eq(&self, other: &Self) -> bool {
        ptr::eq(self, other)
    }
}

impl Eq for Label {}

impl fmt::Debug for Label {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Label({})", self.name)
    }
}

/// Ставит метки в общий список заранее. Первая запись метки делает это сама, но короткий проход по списку
/// там может подождать соседа, а потоку звука ждать нельзя: его метки объявляют при запуске.
pub fn declare(labels: &[&'static Label]) {
    for label in labels {
        label.number();
    }
}

/// Все метки, о которых журнал уже знает: объявленные и хотя бы раз записанные.
pub fn known_labels() -> Vec<&'static Label> {
    let mut directory = Directory::default();
    directory.refresh();
    directory.0
}

/// Метка по номеру для читателя: дочитывает общий список, когда встречает новый номер.
#[derive(Clone, Debug, Default)]
pub(crate) struct Directory(Vec<&'static Label>);

impl Directory {
    pub fn label(&mut self, number: u32) -> Option<&'static Label> {
        if number as usize > self.0.len() {
            self.refresh();
        }
        self.known(number)
    }

    /// То же без дочитывания: для номеров, которые уже встречались.
    pub fn known(&self, number: u32) -> Option<&'static Label> {
        let index = number.checked_sub(UNLISTED + 1)?;
        self.0.get(index as usize).copied()
    }

    fn refresh(&mut self) {
        let mut place = self.0.last().map_or(&FIRST, |label| &label.next);
        while let Some(label) = place.get() {
            self.0.push(label);
            place = &label.next;
        }
    }
}
