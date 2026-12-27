//! Ядро без документа: всё, что общее у клиентов одной сессии.
mod access;
mod entry;
mod lending;
mod news;
mod repeats;
mod work;

pub use news::{Snapshot, Subscribed};

use crate::{
    bell::{Bell, Ear},
    clients::{Clients, Standing},
    events::Stream,
    jobs::Jobs,
    leases::Leases,
    limits::HubLimits,
    record,
    rights::Spending,
    time::Now,
};
use protocol::{ClientId, EventNumber, GestureId, ResourceId, SessionId};
use std::{collections::BTreeMap, time::Duration};

/// Клиенты, права, события, работы, аренды и память об ответах.
///
/// Обычный объект без своих потоков, замков и часов. Сессия держит его под коротким замком рядом с документом,
/// поэтому правка и рассказ о ней, снимок и номер события всегда вместе. Ни один метод не ждёт, не ходит на
/// диск и не зовёт чужой код. Всё, что делается вне замка, — это порты: [`Clock`](crate::Clock),
/// [`Files`](crate::Files), [`OwnerDecisions`](crate::OwnerDecisions).
///
/// После каждого обращения сессия забирает [`take_cleanup`](Self::take_cleanup) и смотрит
/// [`next_deadline`](Self::next_deadline): не позже него она зовёт [`tick`](Self::tick).
pub struct Hub {
    session: SessionId,
    limits: HubLimits,
    now: Now,
    clients: Clients,
    /// Счёт отданных байт переживает переподключения.
    spending: BTreeMap<Standing, Spending>,
    stream: Stream,
    jobs: Jobs,
    leases: Leases,
    dropped_gestures: Vec<(ClientId, GestureId)>,
    last_question: u64,
    for_executors: Bell,
}

/// Что сессия освобождает сама, уже вне замка. Каждый номер приходит сюда ровно один раз, чем бы дело ни
/// кончилось: возвратом, сроком, отзывом права или обрывом.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[must_use = "неосвобождённое так и останется занятым"]
pub struct Cleanup {
    pub resources: Vec<ResourceId>,
    /// Чьи пробы снять с показа.
    pub gestures: Vec<(ClientId, GestureId)>,
}

impl Cleanup {
    pub fn is_empty(&self) -> bool {
        self.resources.is_empty() && self.gestures.is_empty()
    }
}

impl Hub {
    /// `session` — личность этого запуска: у другого запуска она обязана быть другой.
    pub fn new(session: SessionId, limits: HubLimits) -> Self {
        let for_executors = Bell::default();
        Self {
            session,
            limits,
            now: Now::default(),
            clients: Clients::default(),
            spending: BTreeMap::new(),
            stream: Stream::new(),
            jobs: Jobs::new(for_executors.clone()),
            leases: Leases::default(),
            dropped_gestures: Vec::new(),
            last_question: 0,
            for_executors,
        }
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn limits(&self) -> &HubLimits {
        &self.limits
    }

    /// Владелец поменял настройки. Уже выданное не отбирается, новое считается по новым пределам.
    pub fn set_limits(&mut self, limits: HubLimits) {
        self.limits = limits;
    }

    /// Номер последнего события: тот, с которым читают снимок документа.
    pub fn last_event(&self) -> EventNumber {
        self.stream.last()
    }

    /// Будит исполнителей, когда есть за чем прийти.
    pub fn ear_for_executors(&self) -> Ear {
        self.for_executors.ear()
    }

    pub fn take_cleanup(&mut self) -> Cleanup {
        Cleanup {
            resources: self.leases.take_returned(),
            gestures: std::mem::take(&mut self.dropped_gestures),
        }
    }

    /// Закрывает всё, чему вышел срок. Опоздать не страшно: просроченным нельзя пользоваться и до этого.
    pub fn tick(&mut self, now: Now) {
        let now = self.advance(now);
        self.drop_expired_rights();
        self.close_overdue_questions();
        self.leases.end_overdue(now.running);
        self.jobs.check_on_executors(now.running);
        let limits = &self.limits.operations;
        for client in self.clients.iter_mut() {
            client.operations.forget_old(now.running, limits);
        }
        self.settle_up();
        self.forget_the_gone();
    }

    /// Время ядра назад не ходит.
    fn advance(&mut self, now: Now) -> Now {
        self.now = now.not_before(self.now);
        self.now
    }

    /// Рассказывает о переменах в работах и арендах. Зовётся последним в каждом методе, который их трогал.
    fn settle_up(&mut self) {
        for (resource, why) in self.leases.take_ended() {
            record::lease_ended(resource, why);
        }
        self.announce_jobs();
    }

    /// Когда выйдет ближайший срок, по счёту [`Now::running`]. `None` — сроков нет.
    pub fn next_deadline(&self) -> Option<Duration> {
        let now = self.now;
        // Срок права назван в календарном времени, остальные — в ровном.
        let in_running = |unix: u64| {
            let left = Duration::from_secs(unix.saturating_sub(now.unix_seconds));
            now.running.saturating_add(left)
        };
        let of_clients = self.clients.iter().flat_map(|client| {
            [
                client.rights.next_expiry().map(in_running),
                client.questions.next_deadline(),
                client.operations.next_deadline(),
                self.forget_at(client),
            ]
        });
        of_clients
            .chain([
                self.leases.next_deadline(),
                self.jobs.next_deadline(now.running),
            ])
            .flatten()
            .min()
    }
}
