//! Потери тех, кому не досталось кольца. Записать событие им некуда, но каждое посчитано, у каждого потока
//! своё число и время первой и последней потери: по нему видно, задела ли нехватка колец нужный интервал.
use crate::{clock::Moment, ids::ThreadNumber, label::Label, loss::Whose};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};

/// Сколько потоков без кольца журнал помнит поимённо за всё время. На счёт не влияет: потери остальных
/// складываются вместе без имени, поэтому это не настройка.
const NAMED: usize = 64;

/// Номера потоков начинаются с единицы.
const NOBODY: u32 = 0;

struct Row {
    thread: AtomicU32,
    role: AtomicU32,
    /// Начатые и законченные подсчёты. Разница — те, что идут прямо сейчас.
    started: AtomicU64,
    finished: AtomicU64,
    first: AtomicI64,
    last: AtomicI64,
}

/// Где считают потери одного потока.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RefusedPlace(usize);

/// Потери одного потока на один момент.
pub(crate) struct Refused {
    pub whose: Whose,
    /// Номер метки роли, ноль — поток себя не назвал.
    pub role: u32,
    pub records: u64,
    pub first: Moment,
    pub last: Moment,
    /// Ещё столько самое большее считают прямо сейчас, и время их неизвестно.
    pub being_counted: u64,
}

pub(crate) struct Refusals {
    named: Box<[Row]>,
    /// Общая для всех, кому не хватило строки или нельзя узнать, кто он.
    nameless: Row,
}

impl Row {
    fn empty() -> Self {
        Self {
            thread: AtomicU32::new(NOBODY),
            role: AtomicU32::new(0),
            started: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            first: AtomicI64::new(i64::MAX),
            last: AtomicI64::new(i64::MIN),
        }
    }

    fn count(&self, moment: impl FnOnce() -> Moment) {
        // Отметка «считаю» раньше времени потери: см. `boundary`.
        self.started.fetch_add(1, Ordering::SeqCst);
        let at = moment().nanoseconds();
        self.first.fetch_min(at, Ordering::Relaxed);
        self.last.fetch_max(at, Ordering::Relaxed);
        self.finished.fetch_add(1, Ordering::Release);
    }

    fn read(&self) -> Refused {
        // Acquire в паре с Release выше: времена всех этих потерь уже видны. Начатые читаются последними,
        // поэтому их не меньше законченных, и недосчитанная не спрячется за чужой, законченной между чтениями.
        let records = self.finished.load(Ordering::Acquire);
        let [first, last] = [&self.first, &self.last]
            .map(|time| Moment::from_nanoseconds(time.load(Ordering::Relaxed)));
        let being_counted = self.started.load(Ordering::SeqCst) - records;
        let whose = match self.thread.load(Ordering::Relaxed) {
            NOBODY => Whose::Forgotten,
            thread => Whose::Thread(ThreadNumber(thread)),
        };
        Refused {
            whose,
            role: self.role.load(Ordering::Relaxed),
            records,
            first,
            last,
            being_counted,
        }
    }
}

impl Refusals {
    /// Для записей, о которых неизвестно, чьи они.
    pub const NAMELESS: RefusedPlace = RefusedPlace(NAMED);

    pub const BYTES: usize = NAMED * size_of::<Row>();

    pub fn new() -> Self {
        Self {
            named: std::iter::repeat_with(Row::empty).take(NAMED).collect(),
            nameless: Row::empty(),
        }
    }

    /// Место для потока, который впервые остался без кольца. Оно за ним и после его конца.
    pub fn claim(&self, thread: ThreadNumber) -> RefusedPlace {
        let is_claimed = |row: &Row| {
            row.thread
                .compare_exchange(NOBODY, thread.0, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        };
        self.named
            .iter()
            .position(is_claimed)
            .map_or(Self::NAMELESS, RefusedPlace)
    }

    /// Считает одну потерю.
    pub fn count(
        &self,
        place: RefusedPlace,
        role: Option<&'static Label>,
        moment: impl FnOnce() -> Moment,
    ) {
        match self.named.get(place.0) {
            Some(row) => {
                row.role
                    .store(role.map_or(0, Label::number), Ordering::Relaxed);
                row.count(moment);
            }
            None => self.nameless.count(moment),
        }
    }

    pub fn read(&self) -> impl Iterator<Item = Refused> {
        self.named.iter().chain([&self.nameless]).map(Row::read)
    }
}
