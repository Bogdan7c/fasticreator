//! Почему кадр опоздал: какие отрезки среди его причин держали его дольше всего.
//!
//! Отрезки идут одновременно, поэтому их не складывают. У каждого названо своё время: без того, что он сам
//! прождал другую причину. Ожидание работы в 40 мс, внутри которой 38 мс читался файл, указывает на чтение.
use crate::{
    entry::{Entry, IdText, Loss, Period},
    forms::by_name,
    story::Story,
};
use serde::Serialize;
use std::{cmp::Reverse, collections::BTreeMap};
use trace::{EventId, Id, Level, Moment, Phase, Subsystem};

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
    /// События без длительности среди причин: промах кеша, ошибка, команда.
    pub points: Vec<&'a Entry>,
    /// Начались, а конца не видно: либо ещё идут, либо конец потерян.
    pub unfinished: Vec<&'a Entry>,
    /// Время этих отрезков на часы процессора не перевести.
    pub untimed: Vec<&'a Entry>,
    /// На кого причины ссылаются, а записей о них нет.
    pub unknown: Vec<IdText>,
    pub losses: Vec<&'a Loss>,
    /// Подсистемы, которые не писали длительностей: причина может прятаться в них.
    pub blind: Vec<SubsystemName>,
}

impl Explanation<'_> {
    /// Можно ли утверждать, что виноват первый из [`delays`](Self::delays). Нет — среди потерь, слепых
    /// подсистем и неизвестного могла остаться причина важнее.
    pub fn is_certain(&self) -> bool {
        !self.delays.is_empty()
            && self.unfinished.is_empty()
            && self.untimed.is_empty()
            && self.unknown.is_empty()
            && self.losses.is_empty()
            && self.blind.is_empty()
    }
}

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
        for entry in entries {
            match entry.phase {
                Phase::Begin => self.open(&mut stretches, entry.id).begin = Some(entry),
                Phase::End => {
                    let opening = entry.opening().unwrap_or(entry.id);
                    let stretch = self.open(&mut stretches, opening);
                    stretch.end = Some(entry);
                }
                Phase::Instant if !entry.is_about(about) => points.push(entry),
                Phase::Instant | Phase::Counter => {}
            }
        }
        // Что случилось с причинами уже после него, его не держало.
        let is_in_time = |at: Moment| lived.is_none_or(|lived| at <= lived.to);
        points.retain(|entry| is_in_time(self.happened(entry)));
        points.sort_by_key(|entry| (entry.written, entry.id));

        let mut timed = BTreeMap::new();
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
                    timed.insert(*opening, (period, from.error_ns.max(to.error_ns)));
                }
                _ => untimed.push(entry),
            }
        }
        let mut delays: Vec<Delay> = Vec::new();
        let in_time = timed
            .iter()
            .filter(|(_, (period, _))| is_in_time(period.from));
        for (opening, (period, error_ns)) in in_time {
            let Some(stretch) = stretches.get(opening) else {
                continue;
            };
            let Some(entry) = stretch.entry() else {
                continue;
            };
            let waited = self.finished_causes(stretch, *opening, *period, &timed);
            delays.push(Delay {
                entry,
                period: *period,
                length_ns: length(*period),
                own_ns: own_time(*period, lived, waited),
                error_ns: *error_ns,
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

    /// Когда отрезок ждал свои причины. Ждать можно только то, что закончилось раньше него: обратная
    /// ссылка от работы к заказавшему её кадру ожиданием не считается.
    fn finished_causes(
        &self,
        stretch: &Stretch,
        opening: EventId,
        period: Period,
        timed: &BTreeMap<EventId, (Period, u64)>,
    ) -> Vec<Period> {
        let graph = self.graph();
        let mut waited = Vec::new();
        for cause in stretch.causes() {
            let events = match &cause {
                Id::Event(event) => std::slice::from_ref(event),
                cause => graph.events(*cause),
            };
            for event in events {
                // Причиной бывает и конец отрезка: время у него то же.
                let begun = self.entry(*event).and_then(Entry::opening);
                let begun = begun.unwrap_or(*event);
                if let Some((cause, _)) = timed.get(&begun)
                    && begun != opening
                    && cause.to <= period.to
                {
                    waited.push(*cause);
                }
            }
        }
        waited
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
