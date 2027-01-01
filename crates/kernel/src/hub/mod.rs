//! Ядро без документа: всё, что общее у клиентов одной сессии.
mod access;
mod entry;
mod lending;
mod news;
mod project;
mod repeats;
mod several;
mod work;

pub use news::{Snapshot, Subscribed};

use crate::{
    accounts::Accounts,
    bell::{Bell, Ear},
    clients::{Client, Clients, Link, Standing},
    events::Stream,
    jobs::Jobs,
    leases::Leases,
    limits::HubLimits,
    record,
    rights::Permit,
    time::Now,
};
use protocol::{ClientId, EventNumber, GestureId, ProjectId, Refusal, ResourceId, SessionId};
use std::{any::Any, time::Duration};

/// Клиенты, права, события, работы, аренды и память об ответах.
///
/// Обычный объект без своих потоков, замков и часов. Сессия держит его под коротким замком рядом с документом,
/// поэтому правка и рассказ о ней, снимок и номер события всегда вместе. Ни один метод не ждёт, не ходит на
/// диск и не зовёт чужой код. Всё, что делается вне замка, — это порты: [`Clock`](crate::Clock),
/// [`Files`](crate::Files), [`OwnerDecisions`](crate::OwnerDecisions).
///
/// После каждого обращения сессия забирает [`take_cleanup`](Self::take_cleanup) и смотрит
/// [`next_deadline`](Self::next_deadline): не позже него она зовёт [`tick`](Self::tick). Между обращениями
/// исполнитель может пропасть, и срок наступит сразу: пока сессия спит до срока, её будит
/// [`ear_for_tick`](Self::ear_for_tick).
pub struct Hub {
    session: SessionId,
    limits: HubLimits,
    now: Now,
    clients: Clients,
    accounts: Accounts,
    stream: Stream,
    jobs: Jobs,
    leases: Leases,
    dropped_gestures: Vec<(ClientId, GestureId)>,
    last_question: u64,
    /// Для тех, кто смотрит за исполнителями и сдаёт отложенное.
    for_overseers: Bell,
    /// Для тех, кто готовит впрок и после перемены решает заново, чего не хватает.
    for_followers: Bell,
    /// Им отказали, потому что очередь полна. Освободится место — об этом надо сказать: сами они о чужих работах не узнают.
    owes_followers_a_ring: bool,
    for_tick: Bell,
    /// Забытые ответы и новости. Освобождают их вне замка: правка тысяч клипов оставляет такие же большие следы.
    spent: Spent,
}

/// То, что больше никому не нужно.
#[derive(Default)]
#[must_use = "лишнее освобождают вне замка"]
pub(crate) struct Spent(Vec<Box<dyn Any + Send>>);

impl Spent {
    pub fn leave<Gone: Any + Send>(&mut self, gone: Gone) {
        self.0.push(Box::new(gone));
    }

    pub fn leave_all<Gone: Any + Send>(&mut self, gone: Vec<Gone>) {
        if !gone.is_empty() {
            self.leave(gone);
        }
    }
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
    /// `session` — личность этого запуска: у другого запуска она обязана быть другой. `project` — с какого проекта он начинает.
    pub fn new(session: SessionId, project: ProjectId, limits: HubLimits) -> Self {
        let for_overseers = Bell::default();
        let for_tick = Bell::default();
        Self {
            session,
            limits,
            now: Now::default(),
            clients: Clients::default(),
            accounts: Accounts::new(project),
            stream: Stream::new(),
            jobs: Jobs::new(for_overseers.clone(), for_tick.clone()),
            leases: Leases::default(),
            dropped_gestures: Vec::new(),
            last_question: 0,
            for_overseers,
            for_followers: Bell::default(),
            owes_followers_a_ring: false,
            for_tick,
            spent: Spent::default(),
        }
    }

    /// Всё, что стало лишним с прошлого раза.
    pub(crate) fn take_spent(&mut self) -> Spent {
        self.spent.leave_all(self.jobs.take_unstarted());
        std::mem::take(&mut self.spent)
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

    /// Задаёт, с какого номера считать события этого запуска. Зовут до первого клиента.
    pub fn count_events_from(&mut self, number: EventNumber) {
        self.stream.count_from(number);
    }

    /// Задаёт, с какого номера считать работы, аренды и вопросы этого запуска. Зовут до первого клиента.
    pub fn count_handles_from(&mut self, number: u64) {
        self.jobs.count_from(number);
        self.leases.count_from(number);
        self.last_question = number;
    }

    /// Номер из другого запуска ядра: меньше всего, что выдано в этом.
    pub fn is_before_counting(&self, number: EventNumber) -> bool {
        self.stream.is_before_counting(number)
    }

    /// Номер последнего события: тот, с которым читают снимок документа.
    pub fn last_event(&self) -> EventNumber {
        self.stream.last()
    }

    /// Будит исполнителя, который берётся за `kinds`: такая работа готова, или начатой велено остановиться. О чужих видах он не услышит. О том, что
    /// касается одной работы, говорит её собственный звонок: [`JobRun::ear`](crate::JobRun::ear).
    pub fn ear_for_executors(&mut self, kinds: &[&str]) -> Ear {
        self.jobs.ear_for(kinds)
    }

    /// Будит того, кто смотрит за исполнителями и сдаёт отложенные итоги: какой-то работе велено остановиться, готовое поехало на место, или
    /// отложенное снова можно нести.
    pub fn ear_for_overseers(&self) -> Ear {
        self.for_overseers.ear()
    }

    /// Будит тех, кто готовит впрок: [`Host::ear_for_followers`](crate::Host::ear_for_followers).
    pub(crate) fn ear_for_followers(&self) -> Ear {
        self.for_followers.ear()
    }

    /// Стало другим то, о чём клиентам новостью не говорят: ответы служб, открытый проект, чего ждут просьбы.
    pub(crate) fn ring_for_followers(&self) {
        self.for_followers.ring();
    }

    /// Работа, которой мешала рука заказчика или прощание с проектом, могла дождаться.
    pub(crate) fn ring_for_overseers(&self) {
        self.for_overseers.ring();
    }

    /// Будит сессию, когда звать [`tick`](Self::tick) пора раньше, чем обещал
    /// [`next_deadline`](Self::next_deadline): пропал исполнитель работы.
    pub fn ear_for_tick(&self) -> Ear {
        self.for_tick.ear()
    }

    /// Срок, которого сессия ещё не ждёт, наступит раньше обещанного.
    pub fn ring_for_tick(&self) {
        self.for_tick.ring();
    }

    /// Чьё это подключение.
    pub fn standing(&self, link: Link) -> Result<&Standing, Refusal> {
        self.clients.here(link).map(|client| &client.standing)
    }

    /// Будит клиента, когда ему есть что прочитать.
    pub fn ear(&self, link: Link) -> Result<Ear, Refusal> {
        self.clients.here(link).map(|client| client.bell.ear())
    }

    /// Подключён ли этот клиент или ещё может вернуться.
    pub fn knows(&self, client: ClientId) -> bool {
        self.clients.get(client).is_some()
    }

    /// Помнят ли ещё хоть одного чужого клиента: пока да, он вправе отменить своё и сослаться на прежнюю версию.
    pub fn remembers_guests(&self) -> bool {
        self.clients.iter().any(|client| !client.is_owner())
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
        self.leases.end_overdue(now.running);
        self.jobs.check_on_executors(now.running);
        let limits = &self.limits.operations;
        for client in self.clients.iter_mut() {
            let gone = client.operations.forget_old(now.running, limits);
            self.spent.leave_all(gone);
        }
        self.settle_up();
        self.forget_the_gone();
    }

    /// Время ядра назад не ходит.
    fn advance(&mut self, now: Now) -> Now {
        self.now = now.not_before(self.now);
        self.return_abandoned();
        // Вышедший срок отнимает своё раньше, чем что-нибудь отдадут по нынешней просьбе: тика для этого не ждут.
        self.close_changed_rights();
        self.close_overdue_questions();
        self.now
    }

    /// Действует ли ещё разрешение, выданное этому клиенту.
    fn honours(&self, client: &Client, permit: &Permit) -> Result<(), Refusal> {
        let rights = self.accounts.effective(client);
        rights.holds(permit, &client.questions, self.now)
    }

    /// Рассказывает о переменах в работах и арендах. Зовётся последним в каждом методе, который их трогал.
    ///
    /// Закончившиеся права и ответы закрывает раньше: иначе новость скрылась бы от клиента прежде, чем он узнал,
    /// что доступа больше нет.
    fn settle_up(&mut self) {
        self.close_changed_rights();
        self.close_overdue_questions();
        for (resource, why) in self.leases.take_ended() {
            record::lease_ended(resource, why);
        }
        self.announce_jobs();
    }

    /// Когда выйдет ближайший срок, по счёту [`Now::running`]. `None` — сроков нет.
    pub fn next_deadline(&self) -> Option<Duration> {
        let now = self.now;
        let of_clients = self.clients.iter().flat_map(|client| {
            [
                client.questions.next_deadline(),
                client.operations.next_deadline(),
                self.forget_at(client),
            ]
        });
        of_clients
            .chain([
                self.accounts.next_change(now),
                self.leases.next_deadline(),
                self.jobs.next_deadline(now.running),
            ])
            .flatten()
            .min()
    }
}
