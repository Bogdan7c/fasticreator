//! Путь происшествия для человека: на что ушло время и что из чего выросло, от просьбы до экрана. Слова подбирает окно.
use super::{
    incident::{Step, trigger_of},
    signals,
};
use recorder::{Fired, Kin, Signal, Story};
use std::{num::NonZeroUsize, time::Duration};
use trace::Id;

/// Чем кончается путь, лучшее первым: система показа кадр прошла, хотя бы приняла его, он отдан чужой программе, файл готов.
/// Увидел ли картинку человек, не знает никто.
pub const ARRIVALS: &[&str] = &[
    "card.present.passed",
    "card.present.accepted",
    "clients.frame",
    "export.finished",
    "project.saved",
];

// Не настройки: столько строк человек ещё читает подряд. Цепочку любой длины отдаёт чтение `diagnostics.chain`, а сколько звеньев не
// поместилось, сказано рядом.
const MOST_LINKS: NonZeroUsize = NonZeroUsize::new(30).unwrap();
const MOST_DELAYS: usize = 5;

/// Что известно об открытом происшествии.
#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    /// Рассказ ещё разбирают.
    Reading,
    /// Происшествия уже нет.
    Gone,
    Told(Journey),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Journey {
    /// На что ушло время, самое долгое первым. Пусто — длительностей не писали или ждать было нечего.
    pub delays: Vec<(Step, Duration)>,
    /// Звенья по времени. Пусто — происшествие ни о чём одном: момент сберегли рукой.
    pub links: Vec<JourneyLink>,
    pub ends: Vec<JourneyEnd>,
    /// Сколько звеньев всего.
    pub links_in_all: usize,
    /// На сколько могут врать времена.
    pub clock_error: Duration,
    /// Доказано ли, что других звеньев не было.
    pub is_complete: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JourneyLink {
    pub id: Id,
    pub kin: Kin,
    /// Сколько прошло от первого звена. `None` — своих записей у звена нет.
    pub begins: Option<Duration>,
    pub lasted: Duration,
    /// Имена меток, которые о нём говорили.
    pub said: Vec<String>,
    /// Сколько звеньев выросло прямо из него.
    pub effects: usize,
}

/// Путь дошёл до конца.
#[derive(Debug, Clone, PartialEq)]
pub struct JourneyEnd {
    /// Метка из [`ARRIVALS`].
    pub by: String,
    pub after: Duration,
}

impl Journey {
    pub(super) fn of(story: &Story, fired: Fired, signals: &[Signal]) -> Self {
        let subject = trigger_of(story, fired, signals).and_then(|entry| entry.subjects().next());
        let Some(about) = subject else {
            return Self {
                is_complete: true,
                ..Self::default()
            };
        };
        let chain = story.chain(about, ARRIVALS, MOST_LINKS);
        let start = chain.links.iter().find_map(|link| link.lived);
        let start = start.map_or(0, |lived| lived.begins_ns);
        let links = chain.links.iter().map(|link| JourneyLink {
            id: link.id.0,
            kin: link.kin,
            begins: link.lived.map(|lived| since(start, lived.begins_ns)),
            lasted: link.lived.map_or(Duration::ZERO, |lived| {
                since(lived.begins_ns, lived.ends_ns)
            }),
            said: link.said.clone(),
            effects: link.effects.len(),
        });
        Self {
            delays: delays(story, about),
            links: links.collect(),
            ends: chain
                .arrivals
                .iter()
                .map(|end| JourneyEnd {
                    by: end.by.clone(),
                    after: since(0, end.after_ns),
                })
                .collect(),
            links_in_all: chain.links_in_all,
            clock_error: Duration::from_nanos(chain.clock_error_ns),
            is_complete: chain.is_complete,
        }
    }
}

/// Часы разных устройств сверены с погрешностью, и конец может на неё опередить начало: тогда это одно мгновение.
fn since(from: i64, until: i64) -> Duration {
    Duration::from_nanos(u64::try_from(until.saturating_sub(from)).unwrap_or(0))
}

/// Одинаковые шаги складываются: десять проходов видеокарты — один ответ, а не десять.
fn delays(story: &Story, about: Id) -> Vec<(Step, Duration)> {
    let explanation = story.explain(about);
    let mut steps: Vec<(Step, Duration)> = Vec::new();
    for delay in &explanation.delays {
        let step = Step::of(delay.entry.name());
        let own = Duration::from_nanos(delay.own_ns);
        match steps.iter_mut().find(|(known, _)| *known == step) {
            Some((_, whole)) => *whole += own,
            None => steps.push((step, own)),
        }
    }
    steps.retain(|(_, length)| !length.is_zero());
    steps.sort_by_key(|(_, length)| std::cmp::Reverse(*length));
    steps.truncate(MOST_DELAYS);
    steps
}

/// Те же признаки, по которым рекордер завёл происшествие.
pub(super) fn read(story: &Story, fired: Fired) -> Journey {
    Journey::of(story, fired, &signals::table())
}
