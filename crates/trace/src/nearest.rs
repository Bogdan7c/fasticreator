//! Записи снимка. Лежат так же плотно, как в кольцах, поэтому снимок всего журнала не больше самих колец. Не
//! хватает памяти — остаются ближние к событию, ради которого снимали, а о прочих известно, чьи они и с
//! какого расстояния начинаются.
use crate::{
    clock::Moment,
    ids::{EventId, ThreadNumber},
    label::Directory,
    loss::{Loss, LossReason, Lost, Whose},
    record::{Record, WORDS, decode, set_written_at, writer_of, written_at},
    snapshot::Interval,
};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BinaryHeap},
    mem,
};

/// Запись в том же виде, что в кольце: места вдвое меньше, чем у расставленной по полям.
///
/// Пока записи отбирают, время укладки в них отсчитано от события, и сравниваются они по удалённости от
/// него: хранить рядом с каждой ещё и расстояние стоило бы памяти. Готовый снимок держит обычное время.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kept {
    id: EventId,
    words: [u64; WORDS],
}

impl Kept {
    pub const BYTES: usize = size_of::<Self>();

    pub fn decoded(&self, directory: &Directory) -> Option<Record> {
        decode(self.id, &self.words, |number| directory.known(number))
    }

    fn offset(&self) -> i64 {
        written_at(&self.words).nanoseconds()
    }

    fn distance(&self) -> u64 {
        self.offset().unsigned_abs()
    }
}

impl Ord for Kept {
    /// Меньше — ближе к событию.
    fn cmp(&self, other: &Self) -> Ordering {
        let by_time = (self.distance(), self.offset()).cmp(&(other.distance(), other.offset()));
        // На грубых часах у соседних записей одно время. До события ближе та, что написана позже, после — раньше.
        by_time.then_with(|| match self.offset() {
            ..0 => other.id.cmp(&self.id),
            _ => self.id.cmp(&other.id),
        })
    }
}

impl PartialOrd for Kept {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Kept {}

/// Записи одного потока, которым не хватило места.
struct Dropped {
    role: u32,
    records: u64,
}

/// Отбирает записи, ближние к событию.
pub(crate) struct Nearest {
    focus: i64,
    limit: usize,
    /// На вершине — самая дальняя: ей и уступать место. Память взята сразу и больше не растёт.
    heap: BinaryHeap<Kept>,
    dropped: BTreeMap<ThreadNumber, Dropped>,
    /// Расстояние до ближайшей из неуместившихся: всё, что ближе, на месте.
    closest_dropped: Option<u64>,
}

impl Nearest {
    /// Сколько места в `room`, столько записей и останется.
    pub fn new(focus: Moment, room: Vec<Kept>) -> Self {
        // Дальше полутора веков от запуска событие не бывает, а запас не даёт расстоянию переполниться.
        const FARTHEST: i64 = i64::MAX / 2;
        Self {
            focus: focus.nanoseconds().clamp(-FARTHEST, FARTHEST),
            limit: room.capacity(),
            heap: room.into(),
            dropped: BTreeMap::new(),
            closest_dropped: None,
        }
    }

    pub fn offer(&mut self, record: &Record, words: &[u64; WORDS]) {
        let mut offered = Kept {
            id: record.id,
            words: *words,
        };
        let offset = record.written.nanoseconds() - self.focus;
        set_written_at(&mut offered.words, offset);
        if self.heap.len() < self.limit {
            self.heap.push(offered);
            return;
        }
        let extra = match self.heap.peek_mut() {
            Some(mut farthest) if offered < *farthest => mem::replace(&mut *farthest, offered),
            _ => offered,
        };
        self.drop_one(&extra);
    }

    fn drop_one(&mut self, extra: &Kept) {
        let (thread, role) = writer_of(&extra.words);
        let dropped = self
            .dropped
            .entry(thread)
            .or_insert(Dropped { role, records: 0 });
        dropped.records += 1;
        let closest = self.closest_dropped.get_or_insert(u64::MAX);
        *closest = extra.distance().min(*closest);
    }

    /// В каких пределах интервала ни одной записи не пришлось уступить место.
    pub fn unabridged(&self, interval: Interval) -> Interval {
        let Some(closest) = self.closest_dropped else {
            return interval;
        };
        // Минус единица, если место уступила запись самого события: тогда пределы пусты.
        let reach = i64::try_from(closest).unwrap_or(i64::MAX) - 1;
        let [from, to] = [
            self.focus.saturating_sub(reach),
            self.focus.saturating_add(reach),
        ];
        Interval {
            from: interval.from.max(Moment::from_nanoseconds(from)),
            to: interval.to.min(Moment::from_nanoseconds(to)),
            ..interval
        }
    }

    pub fn losses(&self, directory: &Directory) -> impl Iterator<Item = Loss> {
        self.dropped.iter().map(|(thread, dropped)| Loss {
            whose: Whose::Thread(*thread),
            role: directory.known(dropped.role),
            reason: LossReason::OverMemory,
            records: Lost::Exactly(dropped.records),
        })
    }

    /// Отобранное по порядку укладки. Новой памяти не берёт.
    pub fn into_records(self) -> Vec<Kept> {
        let mut records = self.heap.into_vec();
        records.sort_unstable_by_key(|kept| (kept.offset(), kept.id));
        for kept in &mut records {
            let written = self.focus + kept.offset();
            set_written_at(&mut kept.words, written);
        }
        records
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Часы Windows шагают по сто наносекунд: у нескольких записей подряд одно и то же время.
    #[test]
    fn records_of_one_instant_are_ordered_by_their_numbers() {
        let kept = |number: u64, offset: i64| {
            let mut words = [0; WORDS];
            set_written_at(&mut words, offset);
            let id = EventId::new(number);
            Kept { id, words }
        };
        let nearest_first = |offset: i64| {
            let mut records = [3, 1, 2].map(|number| kept(number, offset));
            records.sort();
            records.map(|record| record.id.number())
        };
        assert_eq!(nearest_first(-100), [3, 2, 1], "до события");
        assert_eq!(nearest_first(100), [1, 2, 3], "после события");
        assert!(kept(1, -50) < kept(9, -100), "время важнее номера");
    }
}
