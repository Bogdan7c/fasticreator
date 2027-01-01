//! Дорожки: кольца под записи и порядок, в котором потоки ими владеют.
//!
//! Пишущий занимает дорожку целиком, поэтому пишет в неё один. Закончился — дорожка свободна, но записи
//! остаются на месте: следующий владелец продолжает то же кольцо, и прошлое исчезает только от обычного
//! вытеснения, которое считается. Поэтому тысячи коротких потоков не теряют записей друг друга и не
//! занимают новой памяти.
use crate::{
    bell::Bell,
    boundary::Boundary,
    clock::Moment,
    ids::{EventId, ThreadNumber},
    label::Label,
    loss::Whose,
    record::{RawRecord, WORDS, written_at},
    refusals::{Refusals, Refused},
    ring::{Progress, Ring},
};
use std::{
    num::NonZeroUsize,
    ops::Range,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};

/// Сколько последних владельцев дорожка помнит поимённо. На сами записи и общий счёт не влияет, только на
/// то, чьим именем названы потери: у более давних владелец неизвестен.
const TENANTS_REMEMBERED: NonZeroUsize = NonZeroUsize::new(64).unwrap();
const TENANCY_WORDS: usize = 3;

/// Кольца одной дорожки.
pub(crate) struct Rings {
    pub records: Ring<WORDS>,
    tenancies: Ring<TENANCY_WORDS>,
}

/// Кто владел дорожкой, начиная с какой записи и с какого момента.
#[derive(Clone, Copy)]
struct Tenancy {
    first_position: u64,
    thread: ThreadNumber,
    role: u32,
    since: Moment,
}

/// Чья часть дорожки и сколько в ней записей.
pub(crate) struct Share {
    pub thread: Option<ThreadNumber>,
    /// Номер метки роли, ноль — поток себя не назвал.
    pub role: u32,
    pub records: u64,
    /// Когда этот хозяин пришёл и когда его сменили: всё своё он написал между этими моментами.
    pub since: Moment,
    pub until: Moment,
}

impl Share {
    pub fn whose(&self) -> Whose {
        self.thread.map_or(Whose::Forgotten, Whose::Thread)
    }
}

/// Что успели положить к одному моменту. Всё, чего здесь нет даже начатым, получит время позже него.
pub(crate) struct Cut {
    pub at: Moment,
    /// По номерам дорожек. `None` — дорожкой ещё не пользовались.
    pub lanes: Vec<Option<Progress>>,
    /// Потери потоков без кольца, всегда в одном порядке.
    pub refusals: Vec<Refused>,
}

impl Rings {
    fn new(records: NonZeroUsize) -> Self {
        Self {
            records: Ring::new(records),
            tenancies: Ring::new(TENANTS_REMEMBERED),
        }
    }

    const fn bytes(records: usize) -> usize {
        size_of::<Self>()
            .saturating_add(Ring::<WORDS>::slots_bytes(records))
            .saturating_add(Ring::<TENANCY_WORDS>::slots_bytes(TENANTS_REMEMBERED.get()))
    }

    /// Время самой старой записи кольца. `None` — из него ещё ничего не вытеснено.
    pub fn oldest_kept(&self) -> Option<Moment> {
        let displaced = self.records.displaced();
        if displaced == 0 {
            return None;
        }
        // Пока смотрим, могли вытеснить и её: тогда годится любая следующая.
        (displaced..self.records.written())
            .find_map(|position| self.records.read(position))
            .map(|words| written_at(&words))
    }

    fn begin_tenancy(&self, thread: ThreadNumber, role: Option<&'static Label>, now: Moment) {
        let role = role.map_or(0, Label::number);
        self.tenancies.push(&[
            self.records.written(),
            u64::from(thread.0) | (u64::from(role) << 32),
            now.nanoseconds() as u64,
        ]);
    }

    fn tenancies(&self) -> Vec<Tenancy> {
        let mut known = Vec::new();
        for position in self.tenancies.displaced()..self.tenancies.written() {
            match self.tenancies.read(position) {
                Some([first_position, writer, since]) => known.push(Tenancy {
                    first_position,
                    thread: ThreadNumber(writer as u32),
                    role: (writer >> 32) as u32,
                    since: Moment::from_nanoseconds(since as i64),
                }),
                // Вытесняется с начала: раз пропал этот, всё прочитанное до него тоже устарело, и
                // оставить его значило бы приписать чужие записи.
                None => known.clear(),
            }
        }
        known
    }

    /// Делит записи `range` между теми, кто их писал.
    pub fn shares(&self, range: Range<u64>) -> Vec<Share> {
        if range.is_empty() {
            return Vec::new();
        }
        let tenancies = self.tenancies();
        // Перед первым известным владельцем были и другие, но их имён дорожка уже не помнит.
        let owners = std::iter::once(None).chain(tenancies.iter().map(Some));
        let successors = tenancies.iter().map(Some).chain([None]);
        owners
            .zip(successors)
            .filter_map(|(owner, successor)| {
                let start = owner.map_or(0, |owner| owner.first_position);
                let end = successor.map_or(u64::MAX, |successor| successor.first_position);
                let part = start.max(range.start)..end.min(range.end);
                (!part.is_empty()).then(|| Share {
                    thread: owner.map(|owner| owner.thread),
                    role: owner.map_or(0, |owner| owner.role),
                    records: part.end - part.start,
                    since: owner.map_or(Moment::EARLIEST, |owner| owner.since),
                    until: successor.map_or(Moment::LATEST, |successor| successor.since),
                })
            })
            .collect()
    }
}

struct Lane {
    is_taken: AtomicBool,
    /// Когда освободилась, в порядке освобождений. Ноль — ею ещё не пользовались.
    freed: AtomicU64,
    /// Память берётся, когда дорожка понадобилась впервые, и больше не отдаётся.
    rings: OnceLock<Arc<Rings>>,
}

/// Все дорожки журнала. Их число задано пределом памяти, поэтому расти журналу некуда.
pub(crate) struct Lanes {
    lanes: Box<[Lane]>,
    records_per_lane: NonZeroUsize,
    releases: AtomicU64,
    threads: AtomicU32,
    boundary: Boundary,
    refusals: Refusals,
    bell: Bell,
}

/// Номер дорожки занимает в номере записи 16 бит.
const MOST_LANES: usize = u16::MAX as usize + 1;

impl Lanes {
    /// Память, которая нужна журналу при любом числе дорожек.
    pub const FIXED_BYTES: usize = Refusals::BYTES;

    pub const fn bytes_per_lane(records_per_lane: usize) -> usize {
        size_of::<Lane>().saturating_add(Rings::bytes(records_per_lane))
    }

    pub fn new(count: NonZeroUsize, records_per_lane: NonZeroUsize) -> Self {
        let unused = || Lane {
            is_taken: AtomicBool::new(false),
            freed: AtomicU64::new(0),
            rings: OnceLock::new(),
        };
        Self {
            lanes: std::iter::repeat_with(unused)
                .take(count.get().min(MOST_LANES))
                .collect(),
            records_per_lane,
            releases: AtomicU64::new(0),
            threads: AtomicU32::new(0),
            boundary: Boundary::new(),
            refusals: Refusals::new(),
            bell: Bell::default(),
        }
    }

    pub fn count(&self) -> usize {
        self.lanes.len()
    }

    pub fn taken(&self) -> usize {
        let is_taken = |lane: &&Lane| lane.is_taken.load(Ordering::Relaxed);
        self.lanes.iter().filter(is_taken).count()
    }

    pub fn bytes(&self) -> usize {
        self.used().count() * Rings::bytes(self.records_per_lane.get())
            + self.lanes.len() * size_of::<Lane>()
            + Self::FIXED_BYTES
    }

    /// Дорожки, которыми хоть раз пользовались.
    pub fn used(&self) -> impl Iterator<Item = (u16, &Rings)> {
        (0..=u16::MAX)
            .zip(&self.lanes)
            .filter_map(|(number, lane)| Some((number, &**lane.rings.get()?)))
    }

    pub fn rings(&self, number: u16) -> Option<&Rings> {
        let rings = self.lanes.get(usize::from(number))?.rings.get()?;
        Some(&**rings)
    }

    /// Проводит границу и смотрит, что лежит до неё.
    pub fn cut(&self, at: Moment) -> Cut {
        self.boundary.close(at);
        let progress = |lane: &Lane| Some(lane.rings.get()?.records.progress());
        Cut {
            at,
            lanes: self.lanes.iter().map(progress).collect(),
            refusals: self.refusals.read().collect(),
        }
    }

    /// Счёт потерь тех, кому дорожки не досталось.
    pub fn refusals(&self) -> &Refusals {
        &self.refusals
    }

    /// Звонок тем, кто спит до первой новой записи.
    #[inline]
    pub fn bell(&self) -> &Bell {
        &self.bell
    }

    /// Время записи или потери. Зовут только после отметки о ней: см. [`Boundary`].
    #[inline]
    pub fn moment(&self, now: impl FnOnce() -> Moment) -> Moment {
        self.boundary.moment(now)
    }

    /// Номер новому пишущему. Он остаётся за ним, достанется ему кольцо или нет.
    pub fn number_thread(&self) -> ThreadNumber {
        ThreadNumber(self.threads.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Сколько раз дорожки освобождали. Не изменилось — занимать по-прежнему нечего.
    pub fn releases(&self) -> u64 {
        self.releases.load(Ordering::Acquire)
    }

    /// Занимает дорожку: сначала нетронутую, потом ту, что свободна дольше всех, — её записи старше.
    pub fn take(
        self: &Arc<Self>,
        thread: ThreadNumber,
        role: Option<&'static Label>,
        now: impl FnOnce() -> Moment,
    ) -> Option<Tenure> {
        loop {
            let free = |(_, lane): &(u16, &Lane)| !lane.is_taken.load(Ordering::Relaxed);
            let (number, lane) = (0..=u16::MAX)
                .zip(&self.lanes)
                .filter(free)
                .min_by_key(|(_, lane)| lane.freed.load(Ordering::Relaxed))?;
            // Acquire в паре с Release из `release`: видно всё, что успел записать прежний владелец.
            if lane.is_taken.swap(true, Ordering::Acquire) {
                continue;
            }
            let rings = lane
                .rings
                .get_or_init(|| Arc::new(Rings::new(self.records_per_lane)))
                .clone();
            self.boundary.announce();
            // Время берётся уже владельцем: иначе оно могло бы оказаться раньше последней чужой записи.
            rings.begin_tenancy(thread, role, self.moment(now));
            return Some(Tenure {
                lanes: self.clone(),
                number,
                thread,
                rings,
            });
        }
    }

    fn release(&self, number: u16) {
        let lane = &self.lanes[usize::from(number)];
        lane.freed.store(self.releases() + 1, Ordering::Relaxed);
        lane.is_taken.store(false, Ordering::Release);
        // Только после освобождения: ждущий, увидев новый счёт, обязан увидеть и свободную дорожку.
        self.releases.fetch_add(1, Ordering::Release);
    }
}

/// Владение дорожкой: пока оно живо, пишет в неё только его хозяин. Конец владения освобождает дорожку.
pub(crate) struct Tenure {
    lanes: Arc<Lanes>,
    number: u16,
    thread: ThreadNumber,
    rings: Arc<Rings>,
}

impl Tenure {
    pub fn thread(&self) -> ThreadNumber {
        self.thread
    }

    #[inline]
    pub fn push(
        &self,
        record: &mut RawRecord,
        role: Option<&'static Label>,
        now: impl FnOnce() -> Moment,
    ) -> EventId {
        let position = self
            .rings
            .records
            .push_with(|| record.seal(self.thread, role, self.lanes.moment(now)));
        self.lanes.bell.ring();
        EventId::at(self.number, position)
    }

    /// Тот же пишущий назвался иначе: дальнейшие потери числятся за новой ролью.
    pub fn rename(&self, role: Option<&'static Label>, now: impl FnOnce() -> Moment) {
        self.rings
            .begin_tenancy(self.thread, role, self.lanes.moment(now));
    }
}

impl Drop for Tenure {
    fn drop(&mut self) {
        self.lanes.release(self.number);
    }
}
