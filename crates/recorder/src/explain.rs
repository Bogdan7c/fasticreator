//! Почему кадр опоздал: какие отрезки среди его причин держали его дольше всего.
//!
//! Отрезки идут одновременно, поэтому их не складывают. У каждого названо своё время: без того, что он сам
//! прождал другую причину. Ожидание работы в 40 мс, внутри которой 38 мс читался файл, указывает на чтение.
mod waiting;

use crate::{
    entry::{Entry, IdText, Loss, Period},
    forms::by_name,
    story::Story,
};
use serde::Serialize;
use std::{cmp::Reverse, collections::BTreeMap};
use trace::{EventId, Id, Level, Moment, Phase, Subsystem};
use waiting::{Naming, Timed, Wait, is_work, wait};

/// Отрезок среди причин.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Delay<'a> {
    /// Начало отрезка; у потерянного начала — его конец.
    pub entry: &'a Entry,
    /// На часах процессора.
    #[serde(flatten)]
    pub period: Period,
    pub length_ns: u64,
    /// Своё время внутри жизни кадра: без ожидания собственных причин.
    pub own_ns: u64,
    /// На сколько края отрезка могут быть неверны.
    pub error_ns: u64,
}

/// Подсистема именем.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct SubsystemName(#[serde(with = "by_name")] pub Subsystem);

#[derive(Clone, Debug, Serialize)]
pub struct Explanation<'a> {
    pub about: IdText,
    /// От первого до последнего события о нём.
    pub lived: Option<Period>,
    /// По убыванию своего времени.
    pub delays: Vec<Delay<'a>>,
    /// События без длительности и показания счётчиков среди причин: промах кеша, ошибка, команда.
    pub points: Vec<&'a Entry>,
    /// Начались, а конца не видно: либо ещё идут, либо конец потерян.
    pub unfinished: Vec<&'a Entry>,
    /// Время этих отрезков на часы процессора не перевести.
    pub untimed: Vec<&'a Entry>,
    /// На кого причины ссылаются, а записей о них нет.
    pub unknown: Vec<IdText>,
    /// Не все их причины поместились в запись: какие ещё, узнать нельзя.
    pub cut: Vec<&'a Entry>,
    /// Причины, о которых не видно, ждали их или нет: они надолго пережили того, кто на них сослался. Их
    /// время ни из чьего не вычтено.
    pub unclear: Vec<&'a Entry>,
    pub losses: Vec<&'a Loss>,
    /// Подсистемы, которые не писали длительностей: причина может прятаться в них.
    pub blind: Vec<SubsystemName>,
}

impl Explanation<'_> {
    /// Можно ли утверждать, что виноват первый из [`delays`](Self::delays). Нет — среди потерь, слепых
    /// подсистем и неизвестного могла остаться причина важнее, или его отрыв меньше ошибки часов.
    pub fn is_certain(&self) -> bool {
        !self.delays.is_empty()
            && self.unfinished.is_empty()
            && self.untimed.is_empty()
            && self.unknown.is_empty()
            && self.cut.is_empty()
            && self.unclear.is_empty()
            && self.losses.is_empty()
            && self.blind.is_empty()
            && self.is_lead_beyond_errors()
    }

    /// Больше ли отрыв первого, чем могли соврать часы. Неверным может быть каждый край отрезка.
    fn is_lead_beyond_errors(&self) -> bool {
        let of = |place: usize| {
            let delay = self.delays.get(place);
            delay.map_or((0, 0), |delay| (delay.own_ns, delay.error_ns))
        };
        let ((first, first_error), (second, second_error)) = (of(0), of(1));
        let error = first_error.saturating_add(second_error).saturating_mul(2);
        first > second.saturating_add(error)
    }
}

#[derive(Clone, Copy)]
struct Stretch<'a> {
    begin: Option<&'a Entry>,
    end: Option<&'a Entry>,
}

impl<'a> Stretch<'a> {
    fn entry(&self) -> Option<&'a Entry> {
        self.begin.or(self.end)
    }

    /// Прямые причины отрезка, известные и в начале, и к концу.
    fn causes(&self) -> impl Iterator<Item = Id> {
        [self.begin, self.end]
            .into_iter()
            .flatten()
            .flat_map(Entry::causes)
    }

    /// Как этот отрезок назвал тот своей причиной. `None` — не назвал.
    fn naming_of(&self, other: &Self) -> Option<Naming> {
        let is_other = |id: Id| {
            let mut records = [other.begin, other.end].into_iter().flatten();
            records.any(|entry| id == entry.id.into() || entry.is_about(id))
        };
        let mut named = self.causes().filter(|cause| is_other(*cause)).peekable();
        named.peek()?;
        let mut at_end = self.end.into_iter().flat_map(Entry::causes);
        Some(Naming {
            is_work: named.any(is_work),
            is_at_end: at_end.any(is_other),
        })
    }
}

impl Story {
    pub fn explain(&self, about: impl Into<Id>) -> Explanation<'_> {
        let about = about.into();
        let graph = self.graph();
        let origins = graph.origins(about);
        let concerned = || std::iter::once(&about).chain(&origins);
        let lived = self.lifetime(about);
        let mut points = Vec::new();
        let mut stretches = BTreeMap::<EventId, Stretch>::new();
        let mut events: Vec<EventId> = concerned()
            .flat_map(|id| match id {
                Id::Event(event) => std::slice::from_ref(event),
                id => graph.events(*id),
            })
            .copied()
            .collect();
        events.sort_unstable();
        events.dedup();
        let entries = events.into_iter().filter_map(|event| self.entry(event));
        let entries: Vec<&Entry> = entries.collect();
        let mut cut = entries.clone();
        cut.retain(|entry| entry.misses_links());
        for entry in entries {
            match entry.phase {
                Phase::Begin => self.open(&mut stretches, entry.id).begin = Some(entry),
                Phase::End => {
                    let opening = entry.opening().unwrap_or(entry.id);
                    let stretch = self.open(&mut stretches, opening);
                    stretch.end = Some(entry);
                }
                // Показание счётчика — тоже улика: промах кеша движок пишет именно так.
                Phase::Instant | Phase::Counter if !entry.is_about(about) => points.push(entry),
                Phase::Instant | Phase::Counter => {}
            }
        }
        // Что случилось с причинами уже после него, его не держало.
        let is_in_time = |at: Moment| lived.is_none_or(|lived| at <= lived.to);
        points.retain(|entry| is_in_time(self.happened(entry)));
        points.sort_by_key(|entry| (entry.written, entry.id));

        let mut timed = BTreeMap::<EventId, Timed>::new();
        let (mut unfinished, mut untimed) = (Vec::new(), Vec::new());
        for (opening, stretch) in &stretches {
            let Some(entry) = stretch.entry() else {
                continue;
            };
            let (Some(begin), Some(end)) = (stretch.begin, stretch.end) else {
                if is_in_time(self.happened(entry)) {
                    unfinished.push(entry);
                }
                continue;
            };
            match (self.on_processor(begin.at), self.on_processor(end.at)) {
                (Some(from), Some(to)) => {
                    let period = Period {
                        from: from.at,
                        to: to.at.max(from.at),
                    };
                    timed.insert(
                        *opening,
                        Timed {
                            stretch: *stretch,
                            period,
                            error_ns: from.error_ns.max(to.error_ns),
                        },
                    );
                }
                _ => untimed.push(entry),
            }
        }
        let mut delays: Vec<Delay> = Vec::new();
        let mut unclear = BTreeMap::new();
        let in_time = timed
            .iter()
            .filter(|(_, timed)| is_in_time(timed.period.from));
        for (opening, waiter) in in_time {
            let Some(entry) = waiter.stretch.entry() else {
                continue;
            };
            let mut waited = Vec::new();
            for (cause, naming) in self.named_stretches(&waiter.stretch, *opening) {
                let Some(cause) = timed.get(&cause) else {
                    continue;
                };
                match wait(waiter, cause, naming) {
                    Wait::Waited(together) => waited.push(together),
                    Wait::NotWaited => {}
                    Wait::Unclear => unclear.extend(cause.stretch.entry().map(|one| (one.id, one))),
                }
            }
            delays.push(Delay {
                entry,
                period: waiter.period,
                length_ns: length(waiter.period),
                own_ns: own_time(waiter.period, lived, waited),
                error_ns: waiter.error_ns,
            });
        }
        delays.sort_by_key(|delay| (Reverse(delay.own_ns), delay.entry.id));

        let is_silent = |id: &&Id| match id {
            Id::Event(event) => self.entry(*event).is_none(),
            id => graph.events(**id).is_empty(),
        };
        let mut unknown: Vec<IdText> = concerned().filter(is_silent).copied().map(IdText).collect();
        unknown.sort_unstable();
        let during = lived.or(self.period()).unwrap_or(Period::ALWAYS);
        let blind = self.blind_below(Level::Telemetry, during);
        Explanation {
            about: IdText(about),
            lived,
            delays,
            points,
            unfinished,
            untimed,
            unknown,
            cut,
            unclear: unclear.into_values().collect(),
            losses: self
                .losses()
                .iter()
                .filter(|loss| loss.during.overlaps(during))
                .collect(),
            blind: blind.into_iter().map(SubsystemName).collect(),
        }
    }

    fn lifetime(&self, about: Id) -> Option<Period> {
        let events = self.graph().events(about).iter();
        let moments = events.filter_map(|event| Some(self.happened(self.entry(*event)?)));
        moments.fold(None, |lived: Option<Period>, at| {
            let moment = Period { from: at, to: at };
            Some(lived.map_or(moment, |lived| lived.joined(moment)))
        })
    }

    /// Когда это случилось. Время видеокарты узнают позже самого события, поэтому время укладки годится,
    /// только если перевести его нечем.
    fn happened(&self, entry: &Entry) -> Moment {
        let known = self.on_processor(entry.at);
        known.map_or(entry.written, |time| time.at)
    }

    /// Отрезок с этим началом. Начало могло быть записано и до того, как о нём спросили.
    fn open<'map, 'a>(
        &'a self,
        stretches: &'map mut BTreeMap<EventId, Stretch<'a>>,
        opening: EventId,
    ) -> &'map mut Stretch<'a> {
        stretches.entry(opening).or_insert_with(|| Stretch {
            begin: self
                .entry(opening)
                .filter(|entry| entry.phase == Phase::Begin),
            end: None,
        })
    }

    /// Отрезки, которые этот назвал своими причинами, и как он их назвал. Один и тот же бывает назван дважды:
    /// номером работы в начале и её записью в конце.
    fn named_stretches(&self, stretch: &Stretch, own: EventId) -> BTreeMap<EventId, Naming> {
        let graph = self.graph();
        let mut named = BTreeMap::<EventId, Naming>::new();
        let of_record = |entry: Option<&Entry>, is_at_end: bool| {
            let causes = entry.into_iter().flat_map(Entry::causes);
            causes
                .map(move |cause| (cause, is_at_end))
                .collect::<Vec<_>>()
        };
        let causes = of_record(stretch.begin, false)
            .into_iter()
            .chain(of_record(stretch.end, true));
        for (cause, is_at_end) in causes {
            let events = match &cause {
                Id::Event(event) => std::slice::from_ref(event),
                cause => graph.events(*cause),
            };
            for event in events {
                // Причиной бывает и конец отрезка: время у него то же.
                let begun = self.entry(*event).and_then(Entry::opening);
                let begun = begun.unwrap_or(*event);
                if begun != own {
                    let naming = named.entry(begun).or_default();
                    naming.is_work |= is_work(cause);
                    naming.is_at_end |= is_at_end;
                }
            }
        }
        named
    }
}

fn length(period: Period) -> u64 {
    period
        .to
        .nanoseconds()
        .saturating_sub(period.from.nanoseconds())
        .max(0) as u64
}

/// Время отрезка внутри жизни кадра без ожиданий. Ожидания пересекаются, поэтому вычитается их объединение.
fn own_time(period: Period, lived: Option<Period>, waited: Vec<Period>) -> u64 {
    // Кадр из одной записи о времени жизни не говорит: тогда берётся весь отрезок.
    let window = match lived.filter(|lived| lived.from < lived.to) {
        Some(lived) => match period.common(lived) {
            Some(window) => window,
            None => return 0,
        },
        None => period,
    };
    let mut waited: Vec<Period> = waited
        .into_iter()
        .filter_map(|cause| cause.common(window))
        .collect();
    waited.sort_by_key(|cause| cause.from);
    let mut own = 0;
    let mut reached: Moment = window.from;
    for cause in waited {
        if cause.from > reached {
            own += length(Period {
                from: reached,
                to: cause.from,
            });
        }
        reached = reached.max(cause.to);
    }
    if window.to > reached {
        own += length(Period {
            from: reached,
            to: window.to,
        });
    }
    own
}
