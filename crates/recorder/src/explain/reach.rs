//! До кого дотягивается вопрос «почему»: чьё время могло стать причиной именно этой беды.
//!
//! Граф связывает кадр со всем, что с ним было: и с тем, как его рисовали, и с тем, что за ним не пришло окно. Для цепочки событий это верно,
//! а для вины — нет. Кадры пропали, пока стоял поток картинки; последним он рисовал кадр 5; за кадром 5 потом долго не приходило окно. Окно
//! здесь ни при чём, хотя по связям до него дойти можно.
//!
//! - Работа ведёт к тем, кого она ждала. Кадр, план и команда, ради которых её начали, — заказчики: из их записей берут события, а чужим
//!   временем её не объясняют.
//! - Запись о вреде сама называет, кого не было на месте. Её кадр добавляют, только если он в это время уже был.
//! - Кадр в чужой беде — это то, как его делали: чего он ждал и какие работы были его собственными.
use crate::{
    entry::{Entry, Period},
    explain::waiting::is_work,
    story::Story,
};
use std::collections::{HashSet, VecDeque};
use trace::{EventId, FrameId, Id, Moment, Phase};

pub(super) struct Reach {
    /// Он сам и все, чьё время могло его держать, ближние раньше дальних.
    pub(super) ids: Vec<Id>,
    /// Ради кого всё это делали.
    pub(super) customers: Vec<Id>,
    /// Когда его могли держать. `None` — ограничить нечем.
    pub(super) during: Option<Period>,
}

impl Story {
    pub(super) fn reach(&self, about: Id) -> Reach {
        let harm = match about {
            Id::Event(event) => self.entry(event).filter(|entry| is_instant(entry)),
            _ => None,
        };
        let mut walk = Walk::from(about);
        let during = if let Some(harm) = harm {
            let culprits = self.culprits(harm);
            let lasted = culprits.iter().filter_map(|culprit| self.lasted(*culprit));
            let lasted = lasted.reduce(Period::joined);
            walk.hold(culprits);
            let by_then = Period {
                to: self.happened(harm),
                ..Period::ALWAYS
            };
            lasted.and_then(|lasted| lasted.common(by_then))
        } else {
            self.follow(about, Whose::Asked, &mut walk);
            self.lifetime(about)
        };
        while let Some(reached) = walk.waiting.pop_front() {
            self.follow(reached, Whose::Another, &mut walk);
        }
        let customers = self.customers(&walk);
        Reach {
            ids: walk.found,
            customers,
            during,
        }
    }

    /// Кого винит сама запись о вреде. Не винит никого — остаётся то, о чём она.
    fn culprits(&self, harm: &Entry) -> Vec<Id> {
        let named: Vec<Id> = harm.causes().collect();
        let subjects = harm.subjects();
        let concerned = subjects.filter(|subject| match subject {
            Id::Frame(frame) => !self.came_after(*frame, &named),
            _ => true,
        });
        let concerned: Vec<Id> = concerned.collect();
        named.into_iter().chain(concerned).collect()
    }

    /// Появился ли кадр уже после беды. Такой её только называет: пропавшие кадры не рисовали, и записать о них можно лишь у следующего.
    fn came_after(&self, frame: FrameId, named: &[Id]) -> bool {
        let born = self.lasted(frame.into()).map(|lived| lived.from);
        named.iter().any(|cause| match cause {
            Id::Frame(other) => *other != frame,
            cause if is_work(*cause) => {
                let held = self.lasted(*cause);
                held.zip(born).is_some_and(|(held, born)| held.to <= born)
            }
            _ => false,
        })
    }

    fn follow(&self, id: Id, whose: Whose, walk: &mut Walk) {
        let causes = self.graph().causes(id);
        match (id, whose) {
            (Id::Frame(frame), Whose::Another) => walk.hold(self.making_of(frame)),
            _ if is_work(id) => {
                let (held, ordered): (Vec<Id>, Vec<Id>) =
                    causes.iter().partition(|cause| is_work(**cause));
                walk.hold(held);
                walk.ordered.extend(ordered);
            }
            _ => walk.hold(causes.iter().copied()),
        }
    }

    /// Как кадр делали: чего ждали его отрезки, его собственные работы и план, по которому его заказали.
    fn making_of(&self, frame: FrameId) -> Vec<Id> {
        let entries = self.graph().events(frame).iter();
        let stretches = entries
            .filter_map(|event| self.entry(*event))
            .filter(|entry| !is_instant(entry));
        let waited = stretches.flat_map(Entry::causes);
        let causes = self.graph().causes(frame).iter().copied();
        let own = causes.filter(|cause| match cause {
            Id::Frame(_) => false,
            cause if is_work(*cause) => self.is_own_work(*cause, frame),
            _ => true,
        });
        waited.chain(own).collect()
    }

    /// Работа ли это над самим кадром. О которой записей нет, той оправдания нет: о неизвестном так и скажут.
    fn is_own_work(&self, work: Id, frame: FrameId) -> bool {
        let events = self.graph().events(work);
        let mut entries = events.iter().filter_map(|event| self.entry(*event));
        events.is_empty()
            || entries.any(|entry| {
                entry.is_about(frame) || entry.causes().any(|cause| cause == frame.into())
            })
    }

    /// Заказчики работ и те, из-за кого появились они сами. Работы заказчиков сюда не входят.
    fn customers(&self, walk: &Walk) -> Vec<Id> {
        let mut seen = walk.seen.clone();
        let mut waiting: VecDeque<Id> = walk.ordered.iter().copied().collect();
        let mut customers = Vec::new();
        while let Some(customer) = waiting.pop_front() {
            if !seen.insert(customer) {
                continue;
            }
            customers.push(customer);
            let causes = self.graph().causes(customer).iter().copied();
            waiting
                .extend(causes.filter(|cause| !is_work(*cause) && !matches!(cause, Id::Frame(_))));
        }
        customers
    }

    /// От первой до последней записи о нём; у начала отрезка — до его конца.
    fn lasted(&self, id: Id) -> Option<Period> {
        let lived = self.lifetime(id)?;
        let Id::Event(opening) = id else {
            return Some(lived);
        };
        let closing = self
            .graph()
            .effects(id)
            .iter()
            .find_map(|effect| match effect {
                Id::Event(event) => self.closing(*event, opening),
                _ => None,
            });
        Some(Period {
            to: closing.map_or(lived.to, |closed| closed.max(lived.to)),
            ..lived
        })
    }

    /// Когда закончился отрезок `opening`, если эта запись — его конец.
    fn closing(&self, event: EventId, opening: EventId) -> Option<Moment> {
        let entry = self.entry(event)?;
        (entry.opening() == Some(opening)).then(|| self.happened(entry))
    }
}

pub(super) const fn is_instant(entry: &Entry) -> bool {
    matches!(entry.phase, Phase::Instant | Phase::Counter)
}

/// О ком спросили: о нём самом рассказывают всё, что с ним было.
#[derive(Clone, Copy)]
enum Whose {
    Asked,
    Another,
}

/// Обход в ширину по тем, кого ждали.
struct Walk {
    seen: HashSet<Id>,
    found: Vec<Id>,
    waiting: VecDeque<Id>,
    ordered: Vec<Id>,
}

impl Walk {
    fn from(about: Id) -> Self {
        Self {
            seen: HashSet::from([about]),
            found: vec![about],
            waiting: VecDeque::new(),
            ordered: Vec::new(),
        }
    }

    fn hold(&mut self, causes: impl IntoIterator<Item = Id>) {
        for cause in causes {
            if self.seen.insert(cause) {
                self.found.push(cause);
                self.waiting.push_back(cause);
            }
        }
    }
}
