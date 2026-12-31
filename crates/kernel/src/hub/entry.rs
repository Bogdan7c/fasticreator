//! Подключение, обрыв и возвращение.
use super::Hub;
use crate::{
    bell::Bell,
    clients::{Arrival, Client, Clients, Connected, Link, Presence, Refusals, Standing, Welcomed},
    events::{Cause, News},
    jobs::WhenClientLeaves,
    operations::Operations,
    reasons, record,
    rights::{Questions, Warrant},
    time::Now,
};
use protocol::{ClientId, Delivery, EventBody, JobState, Refusal, RefusalCode, VERSION, Version};
use std::{collections::BTreeMap, time::Duration};

impl Hub {
    /// Пускает клиента. Если он уже был здесь и пришёл через тот же коннектор, прежнее место остаётся за ним:
    /// номер, ответы на операции и работы, которые велено доделать. Права у него те, что сейчас у коннектора.
    pub fn connect(&mut self, arrival: Arrival, now: Now) -> Result<Connected, Refusal> {
        self.advance(now);
        self.forget_the_gone();
        let version = common_version(arrival.greeting.version)?;
        let former = self.former_place(&arrival);
        self.admit(&arrival.standing, former)?;
        let deliveries = common_deliveries(&arrival);
        let (id, welcomed) = match former {
            Some(id) => {
                self.leave(id);
                // Пока его не было, соседа могли урезать: это такой же отзыв, как и любой другой.
                if self.seat_again(id, &arrival, &deliveries) {
                    self.apply_to(id, &Cause::kernel());
                }
                (id, Welcomed::Back)
            }
            None => (self.seat_new(&arrival, &deliveries), Welcomed::Anew),
        };
        self.post(News::new(
            Cause::client(id),
            EventBody::ClientJoined {
                name: arrival.greeting.name,
                kind: arrival.kind,
            },
        ));
        self.settle_up();
        self.forget_the_gone();
        // Клиента только что посадили, поэтому он здесь.
        let client = self.clients.get(id).ok_or_else(vanished)?;
        record::joined(id, client.turn);
        Ok(Connected {
            link: client.link(),
            welcomed,
            version,
            deliveries,
            event: self.stream.last(),
            ear: client.bell.ear(),
        })
    }

    /// Связь закончилась. Аренды возвращаются, пробы снимаются, работы — как велено при заказе. Оборванное
    /// дважды подключение ничего не портит: вернувшийся клиент живёт уже на другом.
    pub fn disconnect(&mut self, link: Link, now: Now) {
        self.advance(now);
        if self.clients.here(link).is_ok() {
            self.leave(link.client);
        }
        self.settle_up();
        self.forget_the_gone();
    }

    /// Владелец отключает клиента насовсем: вместе с работами, которые тот велел доделать.
    pub fn expel(&mut self, by: Link, client: ClientId, now: Now) -> Result<(), Refusal> {
        self.advance(now);
        self.clients.owner(by)?;
        if self.clients.get(client).is_none() {
            return Err(Refusal::new(RefusalCode::NotFound).with("client", client.0));
        }
        self.leave(client);
        self.jobs.stop_where(self.now.running, |job| {
            (job.owner == Some(client)).then_some(JobState::Cancelled)
        });
        self.forget(client);
        self.settle_up();
        Ok(())
    }

    /// Прежнее место того, кто вернулся. Чужому коннектору его не отдают, даже если тот назвал верный номер.
    fn former_place(&self, arrival: &Arrival) -> Option<ClientId> {
        let resume = arrival.greeting.resume.as_ref()?;
        let former = self.clients.get(resume.client)?;
        let is_same = resume.session == self.session && former.standing == arrival.standing;
        is_same.then_some(former.id)
    }

    fn admit(&self, standing: &Standing, former: Option<ClientId>) -> Result<(), Refusal> {
        if *standing == Standing::Owner {
            return Ok(());
        }
        let most = self.limits.clients.guests;
        if most == 0 {
            return Err(Refusal::new(RefusalCode::Forbidden).because(reasons::GUESTS_CLOSED));
        }
        let already_here = former
            .and_then(|id| self.clients.get(id))
            .is_some_and(Client::is_here);
        if self.clients.guests_here() - usize::from(already_here) < most {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Busy)
            .because(reasons::TOO_MANY_CLIENTS)
            .with("most", most))
    }

    fn seat_new(&mut self, arrival: &Arrival, deliveries: &[Delivery]) -> ClientId {
        let id = Clients::next_id();
        self.clients.insert(Client {
            id,
            standing: arrival.standing.clone(),
            kind: arrival.kind,
            name: arrival.greeting.name.clone(),
            turn: 1,
            presence: Presence::Here,
            deliveries: deliveries.to_vec(),
            personal: self.accounts.of(&arrival.standing).newcomers.clone(),
            questions: Questions::default(),
            mailbox: None,
            operations: Operations::default(),
            gestures: BTreeMap::new(),
            warrants: Vec::new(),
            refusals: Refusals::default(),
            bell: Bell::default(),
        });
        id
    }

    /// Сажает вернувшегося на прежнее место. Возвращаются под тем же потолком, что и новые; отвечает, стало ли ему строже.
    fn seat_again(&mut self, id: ClientId, arrival: &Arrival, deliveries: &[Delivery]) -> bool {
        let newcomers = &self.accounts.of(&arrival.standing).newcomers;
        let Some(client) = self.clients.get_mut(id) else {
            return false;
        };
        let is_tighter = client.personal.tighten_to(newcomers);
        client.kind = arrival.kind;
        client.name = arrival.greeting.name.clone();
        client.presence = Presence::Here;
        client.deliveries = deliveries.to_vec();
        is_tighter
    }

    /// Всё, что держалось на живой связи.
    pub(super) fn leave(&mut self, id: ClientId) {
        let now = self.now.running;
        let Some(client) = self.clients.get_mut(id).filter(|client| client.is_here()) else {
            return;
        };
        client.presence = Presence::Away { since: now };
        client.turn += 1;
        self.spent.leave(client.mailbox.take());
        let gestures = std::mem::take(&mut client.gestures);
        let closed = client.questions.clear();
        // Разрешённое «пока не отключится» кончается вместе со связью.
        let visit_ended = client.personal.end_visit();
        // Старый слушатель проснётся и узнает, что его подключения больше нет.
        client.bell.ring();
        self.dropped_gestures
            .extend(gestures.into_keys().map(|gesture| (id, gesture)));
        for closed in closed {
            self.announce_closed(closed, id, Cause::client(id));
        }
        self.leases.end_all_of(id);
        self.jobs.stop_where(now, |job| {
            let goes = job.owner == Some(id) && job.when_client_leaves == WhenClientLeaves::Stop;
            goes.then_some(JobState::Cancelled)
        });
        if visit_ended {
            self.reconsider(id, Cause::client(id));
        }
        record::left(id);
        self.post(News::new(Cause::client(id), EventBody::ClientLeft));
    }

    /// Когда забыть ушедшего. Пока его работы доделываются, на нём держатся их права, а потом нужно время, чтобы
    /// он успел вернуться за итогом.
    pub(super) fn forget_at(&self, client: &Client) -> Option<Duration> {
        let Presence::Away { since } = client.presence else {
            return None;
        };
        let since = since.max(self.jobs.free_since(client.id)?);
        Some(since.saturating_add(self.limits.clients.remembered_for))
    }

    /// Забывает тех, чей срок вышел, и самых давних, если от одного коннектора ушедших слишком много.
    pub(super) fn forget_the_gone(&mut self) {
        let mut gone: BTreeMap<&Standing, Vec<(Duration, ClientId)>> = BTreeMap::new();
        for client in self.clients.iter() {
            if let Some(forget_at) = self.forget_at(client) {
                let gone = gone.entry(&client.standing).or_default();
                gone.push((forget_at, client.id));
            }
        }
        let mut forgotten = Vec::new();
        for mut gone in gone.into_values() {
            gone.sort();
            let extra = gone.len().saturating_sub(self.limits.clients.remembered);
            let goes = |(index, (forget_at, id)): (usize, (Duration, ClientId))| {
                (index < extra || forget_at <= self.now.running).then_some(id)
            };
            forgotten.extend(gone.into_iter().enumerate().filter_map(goes));
        }
        for id in forgotten {
            self.forget(id);
        }
    }

    fn forget(&mut self, id: ClientId) {
        // Забытому продолжать некому, и начатое от его имени тоже кончается.
        if let Some(client) = self.clients.get(id) {
            client.warrants.iter().for_each(Warrant::void);
        }
        self.jobs.stop_where(self.now.running, |job| {
            let is_his_alone =
                job.owner.is_none() && job.permit.is_some_and(|permit| permit.client == id);
            is_his_alone.then_some(JobState::Cancelled)
        });
        self.spent.leave(self.clients.remove(id));
        self.jobs.forget_client(id);
        record::forgotten(id);
    }
}

fn common_version(theirs: Version) -> Result<Version, Refusal> {
    if !VERSION.speaks_with(theirs) {
        let ours = format!("{}.{}", VERSION.major, VERSION.minor);
        return Err(Refusal::new(RefusalCode::Incompatible)
            .because(reasons::VERSION)
            .with("speaks", ours));
    }
    Ok(Version {
        major: VERSION.major,
        minor: VERSION.minor.min(theirs.minor),
    })
}

/// Пути доставки, которые умеют и клиент, и его подключение.
fn common_deliveries(arrival: &Arrival) -> Vec<Delivery> {
    let theirs = arrival.greeting.deliveries.iter().copied();
    let common = theirs.filter(|delivery| arrival.deliveries.contains(delivery));
    common.collect()
}

fn vanished() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CONNECTION_CLOSED)
}
