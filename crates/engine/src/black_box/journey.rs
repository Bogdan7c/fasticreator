//! Путь происшествия для человека: на что ушло время и что из чего выросло, от просьбы до экрана. Слова подбирает окно.
use super::{
    incident::{Step, trigger_of},
    signals,
};
use recorder::{Fired, Kin, Signal, Story, TriggerKind};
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
    /// Звенья по времени. Пусто — происшествие ни о чём одном (момент сберегли рукой), а если `is_complete` при этом ложно —
    /// записи, с которой всё началось, уже нет.
    pub links: Vec<JourneyLink>,
    pub ends: Vec<JourneyEnd>,
    /// Сколько звеньев всего.
    pub links_in_all: usize,
    /// На сколько могут врать времена.
    pub clock_error: Duration,
    /// Доказано ли, что других звеньев не было. У пустого пути — что следить и правда не за чем.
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
        let trigger = trigger_of(story, fired, signals);
        let subject = trigger.and_then(|entry| entry.subjects().next());
        let Some(about) = subject else {
            return Self {
                // Сбережённому рукой записи-причины и не положено. У остальных она была, и её пропажа — не доказательство.
                is_complete: trigger.is_some() || fired.kind == TriggerKind::Manual,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::black_box::{BlackBox, When};
    use recorder::{FragmentState, Settings};
    use std::time::Instant;
    use trace::Recorder;

    /// Записи-причины в рассказе уже нет, и это не то же самое, что её никогда не было: только сбережённый рукой миг и правда ни о чём.
    #[test]
    fn a_lost_beginning_is_not_a_proof_that_there_was_none() {
        let mut settings = Settings::default();
        settings.triggers.after = Duration::ZERO;
        let journal = Recorder::new(settings.rings()).unwrap();
        let black_box = BlackBox::on(journal, settings);
        let kept = black_box.keep_last(Duration::from_secs(1)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let fired = loop {
            let status = black_box.status().unwrap();
            let own = status.fragments.iter().find(|own| own.id == kept).unwrap();
            if own.state == FragmentState::Ready {
                break own.fired;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        };
        let story = black_box.witness().story(When::Around(kept)).unwrap();
        let by_hand = read(&story, fired);
        assert!(by_hand.links.is_empty() && by_hand.is_complete);
        // Те же записи, но рекордер помнит, что поводом была ошибка: самой ошибки среди них нет.
        let by_error = Fired {
            kind: TriggerKind::Error,
            ..fired
        };
        let journey = read(&story, by_error);
        assert!(journey.links.is_empty() && !journey.is_complete);
    }
}
