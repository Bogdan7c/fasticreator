//! Поток событий: один счёт на всех, память о важном для вернувшихся и своя очередь у каждого клиента.
mod mailbox;
mod sight;

pub use mailbox::Batch;

pub(crate) use mailbox::Mailbox;
pub(crate) use sight::Eyes;

use crate::rights::Permit;
use protocol::{ClientId, Event, EventBody, EventNumber, Gap, OperationId, Right, Topic};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

/// Из-за кого и из-за чего.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cause {
    pub client: Option<ClientId>,
    pub operation: Option<OperationId>,
}

impl Cause {
    /// Решение самого ядра: истёк срок, закончилась его собственная работа.
    pub fn kernel() -> Self {
        Self::default()
    }

    pub fn client(client: ClientId) -> Self {
        Self {
            client: Some(client),
            operation: None,
        }
    }

    pub fn operation(client: ClientId, operation: OperationId) -> Self {
        Self {
            client: Some(client),
            operation: Some(operation),
        }
    }
}

/// То, о чём сессия хочет рассказать клиентам.
#[derive(Clone, Debug)]
pub struct News {
    pub cause: Cause,
    pub body: EventBody,
    /// Право сверх обычного для такого события: например, глубокая диагностика вместо сводной.
    pub also_needs: Option<Right>,
}

impl News {
    pub fn new(cause: Cause, body: EventBody) -> Self {
        Self {
            cause,
            body,
            also_needs: None,
        }
    }

    pub fn needing(mut self, right: Right) -> Self {
        self.also_needs = Some(right);
        self
    }
}

/// Событие вместе с тем, кому его можно показать. В очередях лежит одно на всех.
#[derive(Clone)]
pub(crate) struct Posted {
    pub event: Arc<Event>,
    pub also_needs: Option<Right>,
    /// По какому праву это сделано. Отозвали его — подробностей не увидит и тот, кто заказывал.
    pub permit: Option<Permit>,
}

impl Posted {
    /// Доля предела, которую занимает событие.
    pub fn weight(&self) -> usize {
        1 + match &self.event.body {
            EventBody::Edited { touched, .. } | EventBody::Undone { touched, .. } => touched.len(),
            _ => 0,
        }
    }
}

pub(crate) struct Stream {
    last: EventNumber,
    /// Только важное: мимолётное после обрыва никому не нужно.
    kept: VecDeque<Posted>,
    kept_weight: usize,
    /// Последнее выброшенное из памяти по каждой теме.
    forgotten: BTreeMap<Topic, EventNumber>,
}

impl Stream {
    pub fn new() -> Self {
        Self {
            last: EventNumber(0),
            kept: VecDeque::new(),
            kept_weight: 0,
            forgotten: BTreeMap::new(),
        }
    }

    pub fn last(&self) -> EventNumber {
        self.last
    }

    pub fn add(&mut self, news: News, permit: Option<Permit>, most_kept: usize) -> Posted {
        self.last = EventNumber(self.last.0 + 1);
        let posted = Posted {
            event: Arc::new(Event {
                number: self.last,
                client: news.cause.client,
                operation: news.cause.operation,
                body: news.body,
            }),
            also_needs: news.also_needs,
            permit,
        };
        if !posted.event.body.can_be_thinned() {
            self.kept_weight += posted.weight();
            self.kept.push_back(posted.clone());
        }
        while self.kept_weight > most_kept
            && let Some(old) = self.kept.pop_front()
        {
            self.kept_weight -= old.weight();
            let topic = old.event.body.topic();
            self.forgotten.insert(topic, old.event.number);
        }
        posted
    }

    /// Важное после `after`, из всех тем сразу: среди чужих может лежать и адресованное самому клиенту. Если
    /// что-то нужное уже забыто, ничего не досказывает: состояние придётся перечитать целиком, и старые
    /// события его только запутали бы.
    pub fn after(
        &self,
        after: EventNumber,
        topics: &[Topic],
    ) -> Result<impl Iterator<Item = &Posted>, Gap> {
        // Номер из будущего бывает у того, кто помнит другой запуск ядра.
        let is_foreign = after > self.last;
        // Перемены в своих правах важны любому, а лежат они среди вестей о клиентах.
        let mut needed = topics.to_vec();
        needed.push(Topic::Clients);
        needed.sort();
        needed.dedup();
        let is_forgotten = |topic: &Topic| {
            let forgotten = self.forgotten.get(topic);
            forgotten.is_some_and(|number| *number > after)
        };
        if is_foreign || needed.iter().any(is_forgotten) {
            return Err(Gap {
                lost: None,
                topics: needed,
                resume_after: self.last,
            });
        }
        let missed = self.kept.iter();
        Ok(missed.filter(move |posted| posted.event.number > after))
    }
}
