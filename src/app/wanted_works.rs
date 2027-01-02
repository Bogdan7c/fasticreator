//! Просьбы окна, которые ещё не кончились, и чужие работы, за которыми они могут стоять.
//!
//! Общая полоса строится отсюда, а не из столов, которые просили: новая служба попадает в неё сама.
use crate::{
    session::works::{Look, Ticket, Works},
    state::works::{AwaitedNumber, AwaitedWork, WorkStage},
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

/// Просьба, от которой при закрытии окна не осталось бы ничего.
#[derive(Debug, Clone)]
pub struct CutShort {
    pub ticket: Ticket,
    /// Чем она занята, словами для человека.
    pub doing: &'static str,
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

    /// Просьбы, которые закрытие окна оборвало бы без следа. Остановленную не считают: от неё отказались сами.
    pub fn cut_short_by_closing(
        &self,
        works: &Works,
        state_of: impl Fn(&Ticket) -> JobState,
    ) -> Vec<CutShort> {
        let all = self.all.borrow();
        let lost = all.iter().filter(|own| {
            let state = state_of(&own.ticket);
            works.is_all_or_nothing(&own.action) && !state.is_over() && state != JobState::Stopping
        });
        let named = lost.filter_map(|own| {
            Some(CutShort {
                ticket: own.ticket.clone(),
                doing: works.doing(&own.action)?,
            })
        });
        named.collect()
    }

    /// Просьбы, о конце которых окно ещё не слышало, и сколько их было всего.
    #[cfg(test)]
    pub fn known(&self) -> (Vec<Ticket>, u64) {
        let all = self.all.borrow();
        let tickets = all.iter().map(|own| own.ticket.clone());
        (tickets.collect(), self.last.get())
    }

    /// О чём просили после просьбы с таким номером.
    #[cfg(test)]
    pub fn asked_after(&self, number: u64) -> Vec<String> {
        let all = self.all.borrow();
        let later = all.iter().filter(|own| own.number > number);
        later.map(|own| own.action.clone()).collect()
    }

    /// Что показать человеку. Кончившееся забывают: чем кончилось, говорит тот, кто просил.
    pub fn awaited(
        &self,
        works: &Works,
        window: ClientId,
        look_at: impl Fn(&Ticket) -> Look,
        name_of: impl Fn(ClientId) -> String,
    ) -> Vec<AwaitedWork> {
        let mut shown = Vec::new();
        self.all.borrow_mut().retain(|own| {
            let Look { state, counted } = look_at(&own.ticket);
            let stage = match state {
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
                    number: AwaitedNumber::Order(own.number),
                    doing,
                    stage,
                    counted,
                    age: own.since.elapsed(),
                });
            }
            true
        });
        shown
    }

    /// Чужая программа, чья работа занимает те же руки. Свободна хоть одна — ждут не её: вот-вот возьмутся.
    fn ahead_of(&self, own: &Wanted, works: &Works, window: ClientId) -> Option<ClientId> {
        let busy = self.at_work.values();
        let busy = busy.filter(|other| works.share_hands(&own.action, &other.kind));
        let busy: Vec<&AtWork> = busy.collect();
        if works.hands_for(&own.action)? > busy.len() {
            return None;
        }
        let mut owners = busy.iter().filter_map(|other| other.owner);
        owners.find(|owner| *owner != window)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{ClientSettings, EnginePorts, services::models::FETCH, works::fake};
    use protocol::Priority;

    /// Идущая работа этого клиента.
    fn going(kind: &str, number: u64, owner: ClientId) -> Job {
        Job {
            id: JobId(number),
            kind: kind.to_owned(),
            owner: Some(owner),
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
        }
    }

    /// Рук у рода несколько, и чужая программа заняла не все. Просьба окна в очереди лишь на миг, и винить в этом чужую не за что. Заняты все — причина она.
    #[test]
    fn a_program_is_the_reason_only_when_every_hand_is_busy() {
        let hands = ClientSettings::default().staff().at_once.downloads.get();
        assert!(hands > 1, "проверять нечего");
        let ports = EnginePorts::absent(fake::settings()).unwrap();
        let (window, program) = (ClientId(1), ClientId(2));
        let mut wanted = WantedWorks::default();
        wanted.add(FETCH, &Ticket::of_tests(Some(JobId(99))));
        for busy in 0..=hands {
            let queued = |_: &Ticket| JobState::Queued { ahead: None }.into();
            let shown = wanted.awaited(ports.works(), window, queued, |_| "Helper".to_owned());
            let behind = (busy == hands).then(|| "Helper".to_owned());
            let stages: Vec<_> = shown.into_iter().map(|own| own.stage).collect();
            assert_eq!(stages, [WorkStage::Waiting { behind }], "занято {busy}");
            let number = u64::try_from(busy).unwrap();
            wanted.hear(&going(FETCH, number, program));
        }
    }

    /// Чужая программа занята делом того же рода. Просьба, которая уже стала работой, стоит за ней, а той, что ещё составляют, стоять пока негде.
    #[test]
    fn an_order_still_being_made_is_behind_nobody() {
        let ports = EnginePorts::absent(fake::settings()).unwrap();
        let (window, program) = (ClientId(1), ClientId(2));
        let mut wanted = WantedWorks::default();
        wanted.hear(&going("sound.balance", 7, program));
        for placed in [None, Some(JobId(8))] {
            wanted.add("sound.balance", &Ticket::of_tests(placed));
        }
        let queued = |_: &Ticket| JobState::Queued { ahead: None }.into();
        let shown = wanted.awaited(ports.works(), window, queued, |_| "Helper".to_owned());
        let behind = |name: Option<&str>| WorkStage::Waiting {
            behind: name.map(str::to_owned),
        };
        let stages: Vec<_> = shown.into_iter().map(|own| own.stage).collect();
        assert_eq!(stages, [behind(None), behind(Some("Helper"))]);
    }
}
