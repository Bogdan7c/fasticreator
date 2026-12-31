//! Почему кадр опоздал: какие отрезки среди его причин держали его дольше всего.
//!
//! Отрезки идут одновременно, поэтому их не складывают. У каждого названо своё время: без того, что он сам
//! прождал другую причину. Ожидание работы в 40 мс, внутри которой 38 мс читался файл, указывает на чтение.
//!
//! За вину соперничают только те, кто мог вызвать именно эту беду: кто это, решает [`reach`].
mod reach;
mod waiting;

use crate::{
    entry::{Entry, IdText, Loss, Period},
    forms::by_name,
    story::Story,
};
use reach::{Reach, is_instant};
use serde::Serialize;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};
use trace::{EventId, Id, Level, Moment, Phase, Subsystem};
use waiting::{Naming, Timed, Wait, is_work, wait};

/// Отрезок среди причин.
#[derive(Clone, Debug, Serialize)]
pub struct Delay<'a> {
    /// Начало отрезка; у потерянного начала — его конец.
    pub entry: &'a Entry,
    /// На часах процессора.
    #[serde(flatten)]
    pub period: Period,
    pub length_ns: u64,
    /// Своё время внутри жизни кадра или самой беды: без ожидания собственных причин.
    pub own_ns: u64,
    /// На сколько края отрезка могут быть неверны.
    pub error_ns: u64,
    /// Из чего складывается своё время: куски без ожиданий, по порядку.
    #[serde(skip)]
    own: Vec<Period>,
}

/// Отрыв меньше такой доли — это «почти поровну»: 80 мс против 75 никого одного не обвиняют. Не настройка: слова «точно» и «скорее всего» обязаны
/// значить одно и то же у всех.
const CLEAR_LEAD: u64 = 10;

/// Причина, на которую ушло больше всего времени.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leading<Kind> {
    pub kind: Kind,
    /// Всё её время: отрезки, наложенные друг на друга.
    pub length_ns: u64,
    /// `false` — записей не хватает или другая причина заняла столько же, почти столько же или на столько, на сколько могли соврать часы.
    pub is_certain: bool,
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

impl<'a> Explanation<'a> {
    /// Можно ли утверждать, что виноват первый из [`delays`](Self::delays). Нет — среди потерь, слепых подсистем и неизвестного могла
    /// остаться причина важнее, или дело, занявшее больше всего времени, — не его, или другое заняло почти столько же.
    pub fn is_certain(&self) -> bool {
        let first = self.delays.first().map(|delay| delay.entry.name());
        self.leading(Entry::name)
            .is_some_and(|leading| leading.is_certain && first == Some(leading.kind))
    }

    /// На что ушло больше всего времени; какое дело за записью, говорит `kind_of`. Сравнивают всё время каждого дела, а не отдельные
    /// отрезки: два чтения по 40 мс подряд держали столько же, сколько одна работа в 80. `None` — отрезков среди причин нет.
    pub fn leading<Kind: PartialEq>(
        &self,
        kind_of: impl Fn(&'a Entry) -> Kind,
    ) -> Option<Leading<Kind>> {
        let mut times = self.time_by(&kind_of).into_iter();
        let (kind, length_ns) = times.next()?;
        let second = times.next();
        // Неверным может быть каждый край каждого отрезка.
        let error_of = |kind: &Kind| {
            let own = self
                .delays
                .iter()
                .filter(|delay| kind_of(delay.entry) == *kind);
            let errors = own.map(|delay| delay.error_ns.saturating_mul(2));
            errors.fold(0, u64::saturating_add)
        };
        // Нет второй причины — отрываться первой не от чего, но свою ошибку часов она обязана превышать.
        let (its_length, its_error) = second.map_or((0, 0), |(second, its_length)| {
            (its_length, error_of(&second))
        });
        let lead = length_ns.saturating_sub(its_length);
        let is_ahead =
            lead > error_of(&kind).saturating_add(its_error) && lead >= length_ns / CLEAR_LEAD;
        Some(Leading {
            is_certain: is_ahead && self.is_complete(),
            kind,
            length_ns,
        })
    }

    /// Ничего ли не осталось такого, где могла бы прятаться другая причина.
    fn is_complete(&self) -> bool {
        self.unfinished.is_empty()
            && self.untimed.is_empty()
            && self.unknown.is_empty()
            && self.cut.is_empty()
            && self.unclear.is_empty()
            && self.losses.is_empty()
            && self.blind.is_empty()
    }

    /// Сколько времени заняло каждое дело, самое долгое первым; какое дело за записью, говорит `kind_of`. Отрезки одного дела идут и
    /// одновременно, поэтому их время не складывается, а накладывается: два чтения рядом по 40 мс — это 40 мс, а не 80.
    pub fn time_by<Kind: PartialEq>(
        &self,
        kind_of: impl Fn(&'a Entry) -> Kind,
    ) -> Vec<(Kind, u64)> {
        let mut spans: Vec<(Kind, Vec<Period>)> = Vec::new();
        for delay in &self.delays {
            let kind = kind_of(delay.entry);
            match spans.iter_mut().find(|(known, _)| *known == kind) {
                Some((_, own)) => own.extend(&delay.own),
                None => spans.push((kind, delay.own.clone())),
            }
        }
        let lengths = spans.into_iter().map(|(kind, own)| (kind, covered(own)));
        let mut lengths: Vec<_> = lengths.collect();
        lengths.sort_by_key(|(_, length)| Reverse(*length));
        lengths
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
    /// На что ушло время у кадра или работы. Спросили о записи о вреде — кто вызвал именно этот вред: у опоздавшей видеокарты, пропавших
    /// кадров и позднего показа одного и того же кадра виноваты бывают разные.
    pub fn explain(&self, about: impl Into<Id>) -> Explanation<'_> {
        let about = about.into();
        let graph = self.graph();
        let Reach {
            ids: concerned,
            customers,
            during: held,
        } = self.reach(about);
        let lived = self.lifetime(about);
        let mut points = Vec::new();
        let mut stretches = BTreeMap::<EventId, Stretch>::new();
        let events_of = |id: &Id| graph.events(*id).iter().copied();
        let mut events: BTreeSet<EventId> = concerned.iter().flat_map(events_of).collect();
        // Заказчик рассказывает, откуда взялась работа, а его собственное время её не держало.
        let of_customers = customers.iter().flat_map(events_of);
        events.extend(of_customers.filter(|event| self.entry(*event).is_some_and(is_instant)));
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
            let own = own_time(waiter.period, held, waited);
            delays.push(Delay {
                entry,
                period: waiter.period,
                length_ns: length(waiter.period),
                own_ns: own.iter().copied().map(length).sum(),
                error_ns: waiter.error_ns,
                own,
            });
        }
        delays.sort_by_key(|delay| (Reverse(delay.own_ns), delay.entry.id));

        let is_silent = |id: &&Id| match id {
            Id::Event(event) => self.entry(*event).is_none(),
            id => graph.events(**id).is_empty(),
        };
        let silent = concerned.iter().filter(is_silent).copied();
        let mut unknown: Vec<IdText> = silent.map(IdText).collect();
        unknown.sort_unstable();
        let during = held.or(lived).or(self.period());
        let during = during.unwrap_or(Period::ALWAYS);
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

/// Сколько времени покрыто хотя бы одним куском.
fn covered(mut spans: Vec<Period>) -> u64 {
    spans.sort_by_key(|span| span.from);
    let mut whole = 0;
    let mut reached: Option<Moment> = None;
    for span in spans {
        let from = reached.map_or(span.from, |reached| reached.max(span.from));
        if span.to > from {
            whole += length(Period { from, to: span.to });
        }
        reached = Some(reached.map_or(span.to, |reached| reached.max(span.to)));
    }
    whole
}

/// Куски отрезка внутри времени, когда кадр могли держать, без ожиданий. Ожидания пересекаются, поэтому вычитается их объединение.
fn own_time(period: Period, held: Option<Period>, waited: Vec<Period>) -> Vec<Period> {
    // Кадр из одной записи о времени жизни не говорит: тогда берётся весь отрезок.
    let window = match held.filter(|held| held.from < held.to) {
        Some(held) => match period.common(held) {
            Some(window) => window,
            None => return Vec::new(),
        },
        None => period,
    };
    let mut waited: Vec<Period> = waited
        .into_iter()
        .filter_map(|cause| cause.common(window))
        .collect();
    waited.sort_by_key(|cause| cause.from);
    let mut own = Vec::new();
    let mut reached: Moment = window.from;
    for cause in waited {
        if cause.from > reached {
            own.push(Period {
                from: reached,
                to: cause.from,
            });
        }
        reached = reached.max(cause.to);
    }
    if window.to > reached {
        own.push(Period {
            from: reached,
            to: window.to,
        });
    }
    own
}
