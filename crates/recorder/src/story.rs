//! Рассказ: записи одного интервала вместе с тем, чего в них не хватает. Один и тот же вид у памяти,
//! диска и пакета, поэтому и вопросы к ним одни ([`Query`](crate::Query)).
use crate::{
    chapter::{Chapter, Opening},
    entry::{Clock, Entry, Kinds, Loss, LossReason, LostRecords, Period, ProcessorTime, is_wanted},
    history::{self, LevelHistory, Stretch},
    settings::Levels,
    trigger::Fired,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};
use trace::{CauseGraph, ClockId, Comparisons, EventId, Level, Moment, Snapshot, Stamp, Subsystem};

#[derive(Default)]
pub struct Story {
    /// О каком времени рассказ. `None` — записей не нашлось вовсе.
    period: Option<Period>,
    /// По порядку укладки.
    entries: Vec<Entry>,
    pub(crate) losses: Vec<Loss>,
    pub(crate) fired: Vec<Fired>,
    clocks: BTreeMap<ClockId, Clock>,
    /// С какой подробностью и когда записывали.
    levels: Vec<Stretch>,
    opening: Option<Opening>,
    places: OnceLock<HashMap<EventId, usize>>,
    graph: OnceLock<CauseGraph>,
}

impl Story {
    /// `wanted` — что приёмник просил: лишнее, записанное ради другого, сюда не входит. `history` — что и
    /// когда на самом деле записывали.
    pub(crate) fn of_snapshot(
        snapshot: &Snapshot,
        wanted: &Levels,
        history: &LevelHistory,
    ) -> Self {
        // О времени до запуска рекордера рассказать нечего, и делать вид, что тогда ничего не было, нельзя.
        let oldest = snapshot.records().next().map(|record| record.written);
        let begins = oldest.into_iter().chain(history.begins()).min();
        let from = snapshot.interval.from;
        let period = Period {
            from: begins.map_or(from, |begins| from.max(begins)),
            to: snapshot.interval.to.min(snapshot.read_until),
        };
        let mut kinds = Kinds::default();
        let records = snapshot
            .records()
            .filter(|record| is_wanted(wanted, record));
        let entries: Vec<Entry> = records.map(|record| kinds.entry(&record)).collect();
        let is_filtered = entries.len() < snapshot.len();
        let losses = snapshot.losses.iter().map(|loss| {
            let loss = Loss::of(loss, period);
            if is_filtered { loss.weakened() } else { loss }
        });
        let clocks = snapshot.clocks.histories().map(|(id, history)| Clock {
            id: ClockId::Device(id),
            name: history.name.name().to_owned(),
            drift_parts_per_million: history.drift_parts_per_million,
            samples: history.samples.clone(),
        });
        Self {
            period: Some(period),
            losses: losses.collect(),
            clocks: clocks.map(|clock| (clock.id, clock)).collect(),
            levels: history.during(period, wanted),
            entries,
            ..Self::default()
        }
    }

    pub(crate) fn set_opening(&mut self, opening: Opening) {
        self.opening.get_or_insert(opening);
    }

    pub(crate) fn opening(&self) -> Option<Opening> {
        self.opening
    }

    /// Прибавляет главу, прочитанную из файла. Порядок глав не важен: его наводит [`finish`](Self::finish).
    pub(crate) fn add(&mut self, chapter: Chapter) {
        self.widen(chapter.period);
        history::add(&mut self.levels, chapter.period, chapter.levels);
        self.entries.extend(chapter.entries);
        self.losses.extend(chapter.losses);
        self.fired.extend(chapter.fired);
        for clock in chapter.clocks {
            match self.clocks.get_mut(&clock.id) {
                Some(known) => known.samples.extend(clock.samples),
                None => {
                    self.clocks.insert(clock.id, clock);
                }
            }
        }
    }

    pub(crate) fn widen(&mut self, period: Period) {
        self.period = Some(self.period.map_or(period, |known| known.joined(period)));
    }

    /// Оставляет нужное время и не больше `most` записей, ближних к концу.
    pub(crate) fn finish(mut self, during: Period, most: usize) -> Self {
        self.entries.retain(|entry| during.contains(entry.written));
        self.losses.retain(|loss| during.overlaps(loss.during));
        self.fired.retain(|fired| during.contains(fired.at));
        self.entries.sort_by_key(|entry| (entry.written, entry.id));
        if let Some(period) = &mut self.period {
            period.from = period.from.max(during.from);
            period.to = period.to.min(during.to);
        }
        let extra = self.entries.len().saturating_sub(most);
        if extra > 0 {
            let mut dropped = self.entries.drain(..extra);
            let last = dropped.next_back().map(|entry| entry.written);
            drop(dropped);
            if let (Some(to), Some(period)) = (last, &mut self.period) {
                let during = Period { to, ..*period };
                self.losses.push(Loss::of_many(
                    LossReason::ReadLimit,
                    LostRecords::Exactly(extra as u64),
                    during,
                ));
            }
        }
        for clock in self.clocks.values_mut() {
            clock
                .samples
                .sort_by_key(|sample| sample.device_nanoseconds);
            clock.samples.dedup();
        }
        self
    }

    pub fn period(&self) -> Option<Period> {
        self.period
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Чего в рассказе не хватает.
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }

    /// Какие триггеры сработали за это время.
    pub fn fired(&self) -> &[Fired] {
        &self.fired
    }

    pub fn clocks(&self) -> impl Iterator<Item = &Clock> {
        self.clocks.values()
    }

    pub fn entry(&self, id: EventId) -> Option<&Entry> {
        let places = self.places.get_or_init(|| {
            let numbered = self.entries.iter().enumerate();
            numbered.map(|(place, entry)| (entry.id, place)).collect()
        });
        self.entries.get(*places.get(&id)?)
    }

    /// Граф причин. Строится при первом вопросе: пока о причинах не спросили, памяти он не занимает.
    pub fn graph(&self) -> &CauseGraph {
        self.graph.get_or_init(|| CauseGraph::of(&self.entries))
    }

    pub(crate) fn levels(&self) -> &[Stretch] {
        &self.levels
    }

    /// Подсистемы, которые хотя бы часть этого времени не писали подробностей глубже `level`: их молчание
    /// ничего не значит.
    pub fn blind_below(&self, level: Level, during: Period) -> Vec<Subsystem> {
        let levels = history::throughout(&self.levels, during);
        let blind = Subsystem::ALL
            .iter()
            .filter(|subsystem| levels.of(**subsystem) < level);
        blind.copied().collect()
    }

    /// Время записи на часах процессора. `None` — часы источника не сверяли, и перевод неизвестен.
    pub fn on_processor(&self, stamp: Stamp) -> Option<ProcessorTime> {
        let clock = match stamp.clock {
            ClockId::Processor => {
                return Some(ProcessorTime {
                    at: Moment::from_nanoseconds(stamp.nanoseconds),
                    error_ns: 0,
                });
            }
            device @ ClockId::Device(_) => self.clocks.get(&device)?,
        };
        let comparisons = Comparisons {
            drift_parts_per_million: clock.drift_parts_per_million,
            samples: &clock.samples,
        };
        let estimate = comparisons.on_processor(stamp.nanoseconds)?;
        Some(ProcessorTime {
            at: estimate.moment,
            error_ns: u64::try_from(estimate.error.as_nanos()).unwrap_or(u64::MAX),
        })
    }

    /// Момент настенными часами, в миллисекундах от 1970 года. Известен у прочитанного с диска и из пакета.
    pub fn unix_milliseconds(&self, moment: Moment) -> Option<i64> {
        let opening = self.opening?;
        let passed = moment.nanoseconds() - opening.moment.nanoseconds();
        Some(opening.unix_milliseconds + passed / 1_000_000)
    }
}
