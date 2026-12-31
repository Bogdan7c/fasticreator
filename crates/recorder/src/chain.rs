//! Цепочка вокруг одного предмета: из-за чего он появился и что из него выросло, до самого показа.
//!
//! Это не список, а граф: из одной правки вырастает несколько планов, из плана — много кадров. Звенья идут по времени, а связи
//! лежат рядом парами, поэтому разветвления видны. Время каждого звена стоит на часах процессора вместе со своей погрешностью.
use crate::{
    entry::{Entry, IdText, Loss},
    explain::SubsystemName,
    query::{Page, Query, Scope},
    story::Story,
};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    num::NonZeroUsize,
};
use trace::{Id, Phase};

/// Кем звено приходится тому, о ком спросили.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kin {
    /// Из-за него.
    Origin,
    Itself,
    /// Выросло из него.
    Consequence,
}

/// Одно звено: операция, версия, план, кадр, работа.
#[derive(Clone, Debug, Serialize)]
pub struct ChainLink {
    pub id: IdText,
    pub kin: Kin,
    /// Первое и последнее, что о нём записано. `None` — на него только ссылаются или часы его записей не сверены.
    #[serde(flatten)]
    pub lived: Option<Lived>,
    /// Что с ним было: имена меток по порядку, без повторов.
    pub said: Vec<String>,
    /// Прямые причины и следствия внутри цепочки. Следствий несколько — здесь она разветвилась.
    pub causes: Vec<IdText>,
    pub effects: Vec<IdText>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Lived {
    pub begins_ns: i64,
    pub ends_ns: i64,
    /// На сколько могут врать края.
    pub error_ns: u64,
}

/// Звено дошло до конца пути: кадр прошёл очередь показа, файл готов.
#[derive(Clone, Debug, Serialize)]
pub struct Arrival {
    pub id: IdText,
    /// Каким событием.
    pub by: String,
    /// Сколько прошло от начала цепочки: от первой записи о том, с чего она началась.
    pub after_ns: i64,
    pub error_ns: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Chain<'a> {
    pub about: IdText,
    pub links: Vec<ChainLink>,
    /// Сколько звеньев было бы без предела.
    pub links_in_all: usize,
    pub arrivals: Vec<Arrival>,
    /// Наибольшая погрешность часов среди звеньев.
    pub clock_error_ns: u64,
    /// Звенья, на которые ссылаются, а рассказать о них нечего.
    pub unknown: Vec<IdText>,
    pub losses: Vec<&'a Loss>,
    /// Подсистемы, которые не писали длительностей: часть звеньев могла остаться в них.
    pub blind: Vec<SubsystemName>,
    /// Доказано ли, что других звеньев не было.
    pub is_complete: bool,
}

impl Story {
    /// Строит цепочку не длиннее `most` звеньев: ближние к предмету важнее дальних. `arrivals` — метки, которыми путь кончается,
    /// самая верная первой: что считать показом, знает программа, а не рекордер.
    pub fn chain(&self, about: Id, arrivals: &[&str], most: NonZeroUsize) -> Chain<'_> {
        let origins = self.origins(about);
        let is_origin: HashSet<Id> = origins.iter().copied().collect();
        let further = self.followed(about);
        let mut met = HashSet::from([about]);
        // Причины нужны все: без начала цепочка никуда не ведёт. Их на порядки меньше, чем следствий.
        let mut ids = vec![about];
        let every = origins.into_iter().chain(further);
        ids.extend(every.filter(|id| self.is_a_link(*id) && met.insert(*id)));
        let links_in_all = ids.len();
        ids.truncate(most.get());
        let shown: HashSet<Id> = ids.iter().copied().collect();
        let mut links: Vec<ChainLink> = ids
            .iter()
            .map(|id| {
                let kin = match *id {
                    own if own == about => Kin::Itself,
                    own if is_origin.contains(&own) => Kin::Origin,
                    _ => Kin::Consequence,
                };
                self.link(*id, kin, &shown)
            })
            .collect();
        links.sort_by_key(|link| (link.lived.map_or(i64::MAX, |own| own.begins_ns), link.id));
        // Чего не хватает, у цепочки и у страницы записей о ней одно и то же.
        let page = Page::first(NonZeroUsize::MIN);
        let [back, forth] = [Scope::OriginsOf(about), Scope::ConsequencesOf(about)].map(|scope| {
            self.answer(&Query {
                scope,
                ..Query::everything(page)
            })
        });
        let unknown: BTreeSet<_> = back.unknown.into_iter().chain(forth.unknown).collect();
        let mut blind = back.blind;
        for own in forth.blind {
            if !blind.contains(&own) {
                blind.push(own);
            }
        }
        Chain {
            about: IdText(about),
            arrivals: self.arrivals(&links, arrivals),
            clock_error_ns: links
                .iter()
                .filter_map(|link| link.lived)
                .map(|own| own.error_ns)
                .max()
                .unwrap_or(0),
            is_complete: back.is_complete && forth.is_complete && links_in_all == links.len(),
            links,
            links_in_all,
            unknown: unknown.into_iter().collect(),
            losses: back.losses,
            blind,
        }
    }

    /// Запись, на которую сослались, — звено, только если она ни о ком другом: иначе звено — тот, о ком она.
    fn is_a_link(&self, id: Id) -> bool {
        match id {
            Id::Event(event) => {
                let entry = self.entry(event);
                entry.is_none_or(|entry| entry.subjects().next().is_none())
            }
            _ => true,
        }
    }

    fn said_about(&self, id: Id) -> impl Iterator<Item = &Entry> {
        let events = self.graph().events(id).iter();
        let own = match id {
            Id::Event(event) => self.entry(event),
            _ => None,
        };
        events.filter_map(|event| self.entry(*event)).chain(own)
    }

    fn link(&self, id: Id, kin: Kin, shown: &HashSet<Id>) -> ChainLink {
        let mut said: Vec<String> = Vec::new();
        let mut lived: Option<Lived> = None;
        let mut entries: Vec<_> = self.said_about(id).collect();
        entries.sort_by_key(|entry| (entry.written, entry.id));
        entries.dedup_by_key(|entry| entry.id);
        for entry in entries {
            if !said.iter().any(|name| name == entry.name()) {
                said.push(entry.name().to_owned());
            }
            let Some(time) = self.on_processor(entry.at) else {
                continue;
            };
            let at = time.at.nanoseconds();
            let own = lived.get_or_insert(Lived {
                begins_ns: at,
                ends_ns: at,
                error_ns: 0,
            });
            own.begins_ns = own.begins_ns.min(at);
            own.ends_ns = own.ends_ns.max(at);
            own.error_ns = own.error_ns.max(time.error_ns);
        }
        let near = |ids: &[Id]| {
            let near = ids.iter().filter(|own| shown.contains(own));
            near.copied().map(IdText).collect()
        };
        ChainLink {
            id: IdText(id),
            kin,
            lived,
            said,
            causes: near(self.graph().causes(id)),
            effects: near(self.graph().effects(id)),
        }
    }

    fn arrivals(&self, links: &[ChainLink], names: &[&str]) -> Vec<Arrival> {
        let Some(start) = links.iter().filter_map(|link| link.lived).next() else {
            return Vec::new();
        };
        let known: HashSet<Id> = links.iter().map(|link| link.id.0).collect();
        let mut arrivals: HashMap<Id, (usize, Arrival)> = HashMap::new();
        for link in links {
            for entry in self.said_about(link.id.0) {
                let rank = names.iter().position(|name| *name == entry.name());
                // Начало отрезка — ещё не конец пути. А запись о кадре и его работе говорит об одном конце, а не о двух.
                let mut named = entry.subjects().filter(|id| known.contains(id));
                let is_first = named.next().is_none_or(|first| first == link.id.0);
                let rank = rank.filter(|_| entry.phase != Phase::Begin && is_first);
                let Some((rank, time)) = rank.zip(self.on_processor(entry.at)) else {
                    continue;
                };
                let arrival = Arrival {
                    id: link.id,
                    by: entry.name().to_owned(),
                    after_ns: time.at.nanoseconds() - start.begins_ns,
                    error_ns: time.error_ns.saturating_add(start.error_ns),
                };
                // Кадр могут показать не раз: путь кончился в первый.
                let own = (rank, arrival);
                let order = |own: &(usize, Arrival)| (own.0, own.1.after_ns);
                match arrivals.get_mut(&link.id.0) {
                    Some(known) if order(known) <= order(&own) => {}
                    Some(known) => *known = own,
                    None => {
                        arrivals.insert(link.id.0, own);
                    }
                }
            }
        }
        let mut arrivals: Vec<_> = arrivals.into_values().map(|(_, own)| own).collect();
        arrivals.sort_by_key(|own| (own.after_ns, own.id));
        arrivals
    }
}
