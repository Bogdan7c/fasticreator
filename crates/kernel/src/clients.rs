//! Кто подключён, кто ушёл и может вернуться.
use crate::{
    bell::{Bell, Ear},
    detail::{Detail, ToldRefusal},
    events::{Eyes, Mailbox},
    limits::ClientLimits,
    operations::Operations,
    reasons,
    rights::{Effective, Permit, Personal, Questions, Warrant},
    time::Now,
};
use protocol::{
    ClientId, ClientKind, ClientName, ConnectorId, Delivery, EventNumber, GestureId, Grant,
    Greeting, Participant, Refusal, RefusalCode, RefusalNote, VariantId, Version,
};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

/// Чьё это подключение. Решает адаптер по каналу, который он сам проверил, а не по словам клиента.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// Сам владелец: только он выдаёт права, отвечает на вопросы и отключает других.
    Owner,
    Guest(ConnectorId),
}

/// Тот, кто пришёл. Прав он с собой не приносит: их ядру говорит владелец, и действуют они на весь коннектор.
#[derive(Clone, Debug)]
pub struct Arrival {
    pub greeting: Greeting,
    pub standing: Standing,
    pub kind: ClientKind,
    /// Какими путями это подключение умеет отдавать кадры и звук.
    pub deliveries: Vec<Delivery>,
}

/// Одно подключение. После обрыва, отзыва или возвращения клиента старое подключение ничего не может.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub(crate) client: ClientId,
    turn: u64,
}

impl Link {
    pub fn client(self) -> ClientId {
        self.client
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Welcomed {
    /// Новый клиент. Если он просился на прежнее место, его там уже не помнят, и ключи повтора не действуют.
    Anew,
    /// Тот же клиент: его номер, ответы на операции и доделываемые работы на месте.
    Back,
}

pub struct Connected {
    pub link: Link,
    pub welcomed: Welcomed,
    /// Версия языка, на которой говорят обе стороны.
    pub version: Version,
    pub deliveries: Vec<Delivery>,
    /// Последнее событие к этому мигу.
    pub event: EventNumber,
    /// Будит, когда клиенту есть что прочитать.
    pub ear: Ear,
}

pub(crate) struct Client {
    pub id: ClientId,
    pub standing: Standing,
    pub kind: ClientKind,
    pub name: ClientName,
    pub turn: u64,
    pub presence: Presence,
    pub deliveries: Vec<Delivery>,
    /// Что владелец решил об этом подключении поверх прав коннектора.
    pub personal: Personal,
    pub questions: Questions,
    /// `None` — не подписан.
    pub mailbox: Option<Mailbox>,
    pub operations: Operations,
    pub gestures: BTreeMap<GestureId, Permit>,
    /// Дела, которые служба продолжает по прежней просьбе этого клиента.
    pub warrants: Vec<Warrant>,
    pub refusals: Refusals,
    pub bell: Bell,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    Here,
    Away { since: Duration },
}

impl Client {
    pub fn link(&self) -> Link {
        Link {
            client: self.id,
            turn: self.turn,
        }
    }

    fn is_connected_by(&self, link: Link) -> bool {
        self.is_here() && self.turn == link.turn
    }

    pub fn is_owner(&self) -> bool {
        self.standing == Standing::Owner
    }

    pub fn is_here(&self) -> bool {
        self.presence == Presence::Here
    }

    /// `rights` — что ему сейчас можно: [`Accounts::effective`](crate::accounts::Accounts::effective).
    pub fn eyes<'a>(&'a self, rights: Effective<'a>, now: Now) -> Eyes<'a> {
        Eyes {
            client: self.id,
            is_owner: self.is_owner(),
            rights,
            questions: &self.questions,
            now,
        }
    }

    pub const fn connector(&self) -> Option<&ConnectorId> {
        match &self.standing {
            Standing::Owner => None,
            Standing::Guest(connector) => Some(connector),
        }
    }

    /// `allowed` — сколько документа видно тому, кому рассказывают.
    pub fn participant(
        &self,
        grants: Vec<Grant>,
        allowed: impl Fn(VariantId) -> Detail,
    ) -> Participant {
        Participant {
            id: self.id,
            name: self.name.clone(),
            kind: self.kind,
            connector: self.connector().cloned(),
            is_here: self.is_here(),
            grants,
            rules: self.personal.rules(),
            refusals: self.refusals.notes(allowed),
        }
    }
}

/// Последние отказы одного клиента, одинаковые — одной строкой.
#[derive(Default)]
pub(crate) struct Refusals(Vec<Noted>);

struct Noted {
    told: ToldRefusal,
    times: u64,
    last: EventNumber,
    told_at: Duration,
}

impl Refusals {
    /// Записывает отказ и отвечает, стоит ли рассказывать о нём событием.
    pub fn note(
        &mut self,
        told: &ToldRefusal,
        event: EventNumber,
        now: Duration,
        limits: &ClientLimits,
    ) -> bool {
        let refusal = &told.refusal;
        let is_same = |known: &Refusal| {
            (
                known.code,
                &known.reason,
                known.missing_right,
                &known.object,
            ) == (
                refusal.code,
                &refusal.reason,
                refusal.missing_right,
                &refusal.object,
            )
        };
        let known = self.0.iter_mut().find(|noted| is_same(&noted.told.refusal));
        if let Some(noted) = known {
            noted.times += 1;
            noted.last = event;
            let is_time = now >= noted.told_at.saturating_add(limits.same_refusal_after);
            if is_time {
                noted.told_at = now;
            }
            return is_time;
        }
        self.0.push(Noted {
            told: told.clone(),
            times: 1,
            last: event,
            told_at: now,
        });
        if self.0.len() > limits.refusals {
            self.0.remove(0);
        }
        true
    }

    pub fn notes(&self, allowed: impl Fn(VariantId) -> Detail) -> Vec<RefusalNote> {
        let notes = self.0.iter().map(|noted| RefusalNote {
            refusal: noted.told.within(&allowed),
            times: noted.times,
            last: noted.last,
        });
        notes.collect()
    }
}

/// Последний выданный номер. Общий на программу, а не на ядро: иначе подключение или разрешение от закрытой
/// сессии совпало бы номером с чужим клиентом новой, в том числе с владельцем.
static LAST_CLIENT: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub(crate) struct Clients {
    list: BTreeMap<ClientId, Client>,
}

impl Clients {
    pub fn next_id() -> ClientId {
        ClientId(LAST_CLIENT.fetch_add(1, Ordering::Relaxed) + 1)
    }

    pub fn insert(&mut self, client: Client) {
        self.list.insert(client.id, client);
    }

    #[must_use = "клиента вместе с памятью об ответах освобождают вне замка"]
    pub fn remove(&mut self, id: ClientId) -> Option<Client> {
        self.list.remove(&id)
    }

    pub fn get(&self, id: ClientId) -> Option<&Client> {
        self.list.get(&id)
    }

    pub fn get_mut(&mut self, id: ClientId) -> Option<&mut Client> {
        self.list.get_mut(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Client> {
        self.list.values()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Client> {
        self.list.values_mut()
    }

    /// Все, кто пришёл этим путём: и подключённые, и те, кого ещё ждут обратно.
    pub fn of(&self, standing: &Standing) -> Vec<ClientId> {
        let his = self.iter().filter(|client| client.standing == *standing);
        his.map(|client| client.id).collect()
    }

    pub fn here(&self, link: Link) -> Result<&Client, Refusal> {
        self.get(link.client)
            .filter(|client| client.is_connected_by(link))
            .ok_or_else(closed)
    }

    pub fn here_mut(&mut self, link: Link) -> Result<&mut Client, Refusal> {
        self.get_mut(link.client)
            .filter(|client| client.is_connected_by(link))
            .ok_or_else(closed)
    }

    /// Клиент, который подключён или ещё может вернуться.
    pub fn known_mut(&mut self, link: Link) -> Result<&mut Client, Refusal> {
        self.get_mut(link.client).ok_or_else(closed)
    }

    pub fn owner(&self, link: Link) -> Result<&Client, Refusal> {
        let client = self.here(link)?;
        if client.is_owner() {
            Ok(client)
        } else {
            Err(Refusal::new(RefusalCode::Forbidden).because(reasons::OWNER_ONLY))
        }
    }

    pub fn guests_here(&self) -> usize {
        let guests = self.iter().filter(|c| c.is_here() && !c.is_owner());
        guests.count()
    }
}

fn closed() -> Refusal {
    Refusal::new(RefusalCode::Forbidden).because(reasons::CONNECTION_CLOSED)
}
