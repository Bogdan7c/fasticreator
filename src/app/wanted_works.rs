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
                    behind: self.ahead_of(own, works, window).map(&name_of),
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
