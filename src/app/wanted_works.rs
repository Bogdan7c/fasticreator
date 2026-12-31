//! Просьбы окна, которые ещё не кончились, и чужие работы, за которыми они могут стоять.
//!
//! Общая полоса строится отсюда, а не из столов, которые просили: новая служба попадает в неё сама.
use crate::{
    session::works::{Ticket, Works},
    state::works::{AwaitedWork, WorkStage},
};
use protocol::{ClientId, Job, JobId, JobState};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    time::Instant,
};

#[derive(Default)]
pub(super) struct WantedWorks {
    all: RefCell<Vec<Wanted>>,
    last: Cell<u64>,
    /// Кто сейчас занят делом: по словам ядра, а не по диску или очереди.
    at_work: BTreeMap<JobId, AtWork>,
}

struct Wanted {
    number: u64,
    action: String,
    ticket: Ticket,
    since: Instant,
}

struct AtWork {
    kind: String,
    owner: Option<ClientId>,
}

impl WantedWorks {
    pub fn add(&self, action: &str, ticket: &Ticket) {
        self.last.set(self.last.get() + 1);
        self.all.borrow_mut().push(Wanted {
            number: self.last.get(),
            action: action.to_owned(),
            ticket: ticket.clone(),
            since: Instant::now(),
        });
    }

    /// Ядро рассказало о работе, чья бы она ни была.
    pub fn hear(&mut self, job: &Job) {
        if job.state.is_over() {
            self.at_work.remove(&job.id);
        } else if !matches!(job.state, JobState::Queued { .. }) {
            let own = AtWork {
                kind: job.kind.clone(),
                owner: job.owner,
            };
            self.at_work.insert(job.id, own);
        }
    }

    /// Часть новостей пропала, и ядро перечислило работы заново.
    pub fn hear_all(&mut self, jobs: &[Job]) {
        self.at_work.clear();
        jobs.iter().for_each(|job| self.hear(job));
    }

    pub fn find(&self, number: u64) -> Option<Ticket> {
        let all = self.all.borrow();
        let own = all.iter().find(|own| own.number == number)?;
        Some(own.ticket.clone())
    }

    /// Что показать человеку. Кончившееся забывают: чем кончилось, говорит тот, кто просил.
    pub fn awaited(
        &self,
        works: &Works,
        window: ClientId,
        state_of: impl Fn(&Ticket) -> JobState,
        name_of: impl Fn(ClientId) -> String,
    ) -> Vec<AwaitedWork> {
        let mut shown = Vec::new();
        self.all.borrow_mut().retain(|own| {
            let stage = match state_of(&own.ticket) {
                JobState::Queued { .. } => WorkStage::Waiting {
                    // Просьба, которую ещё составляют, ни за кем не стоит.
                    behind: Some(own)
                        .filter(|own| own.ticket.is_placed())
                        .and_then(|own| self.ahead_of(own, works, window))
                        .map(&name_of),
                },
                JobState::Running { progress } | JobState::Publishing { progress } => {
                    WorkStage::Underway { share: progress }
                }
                JobState::Paused => WorkStage::Paused,
                JobState::Stopping => WorkStage::Stopping,
                JobState::Done { .. }
                | JobState::Outdated
                | JobState::Failed { .. }
                | JobState::Cancelled => return false,
            };
            // Без слова нечего и показать: такого действия у служб нет, и просьба кончится отказом.
            if let Some(doing) = works.doing(&own.action) {
                shown.push(AwaitedWork {
                    number: own.number,
                    doing,
                    stage,
                    age: own.since.elapsed(),
                });
            }
            true
        });
        shown
    }

    /// Чужая программа, чья работа занимает те же руки.
    fn ahead_of(&self, own: &Wanted, works: &Works, window: ClientId) -> Option<ClientId> {
        let mut busy = self.at_work.values();
        busy.find_map(|other| {
            let owner = other.owner.filter(|owner| *owner != window)?;
            works.share_hands(&own.action, &other.kind).then_some(owner)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::EnginePorts;
    use protocol::Priority;

    /// Чужая программа занята делом того же рода. Просьба, которая уже стала работой, стоит за ней, а той, что ещё составляют, стоять пока негде.
    #[test]
    fn an_order_still_being_made_is_behind_nobody() {
        let ports = EnginePorts::absent().unwrap();
        let (window, program) = (ClientId(1), ClientId(2));
        let mut wanted = WantedWorks::default();
        wanted.hear(&Job {
            id: JobId(7),
            kind: "sound.balance".to_owned(),
            owner: Some(program),
            operation: None,
            input: None,
            versions: Default::default(),
            after: Vec::new(),
            priority: Priority::Interactive,
            can_cancel: true,
            outlives_client: false,
            limits: Default::default(),
            cost: Default::default(),
            state: JobState::Running { progress: None },
        });
        for placed in [None, Some(JobId(8))] {
            wanted.add("sound.balance", &Ticket::of_tests(placed));
        }
        let queued = |_: &Ticket| JobState::Queued { ahead: None };
        let shown = wanted.awaited(ports.works(), window, queued, |_| "Helper".to_owned());
        let behind = |name: Option<&str>| WorkStage::Waiting {
            behind: name.map(str::to_owned),
        };
        let stages: Vec<_> = shown.into_iter().map(|own| own.stage).collect();
        assert_eq!(stages, [behind(None), behind(Some("Helper"))]);
    }
}
