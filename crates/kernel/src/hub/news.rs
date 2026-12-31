//! События: рассказать, подписать, досказать, снять снимок.
use super::Hub;
use crate::{
    clients::Link,
    detail::ToldRefusal,
    events::{Batch, Cause, Mailbox, News, Overflow, Unread},
    reasons, record,
    rights::Permit,
    time::Now,
};
use protocol::{
    ClientId, EventBody, EventNumber, Grant, Job, Lease, Participant, Question, Refusal,
    RefusalCode, RefusalNote, Right, Subscribe, Topic, Value, VariantId,
};
use std::collections::BTreeMap;

/// Всё, что ядро знает для этого клиента, и номер события, на котором снимок сделан. Дальше события идут после
/// `event`. Документ той же версии сессия читает под тем же замком.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub event: EventNumber,
    pub grants: Vec<Grant>,
    pub jobs: Vec<Job>,
    pub leases: Vec<Lease>,
    /// Показ каждого варианта, который клиент видит: последнее из событий о нём.
    pub playback: BTreeMap<VariantId, Value>,
    /// Вопросы без ответа: владельцу — все, остальным — свои.
    pub questions: Vec<Question>,
    /// В чём этому клиенту отказали.
    pub refusals: Vec<RefusalNote>,
    /// Кто ещё работает с проектом. Видит только владелец.
    pub participants: Vec<Participant>,
}

/// Ответ на подписку.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscribed {
    pub event: EventNumber,
    /// Темы, на которые у клиента нет права. Из них придёт только его собственное.
    pub closed: Vec<Topic>,
}

impl Hub {
    /// Рассказывает клиентам о том, что только что произошло. Никого из них не ждёт.
    pub fn publish(&mut self, news: News, now: Now) -> EventNumber {
        self.advance(now);
        self.settle_up();
        self.post(news)
    }

    pub(super) fn post(&mut self, news: News) -> EventNumber {
        self.tell(news, None)
    }

    pub(super) fn tell(&mut self, news: News, permit: Option<Permit>) -> EventNumber {
        if moves_followers(&news.body) {
            self.for_followers.ring();
        }
        let (posted, forgotten) = self.stream.add(news, permit, self.limits.events.kept);
        self.spent.leave_all(forgotten);
        for client in self.clients.iter_mut() {
            let Some(mut mailbox) = client.mailbox.take() else {
                continue;
            };
            let rights = &self.accounts.of(&client.standing).rights;
            let eyes = client.eyes(rights, self.now);
            if eyes.is_for_him(&posted, mailbox.topics()) {
                let put = mailbox.put(posted.clone(), self.limits.events.waiting);
                if let Err(Overflow { gap, lost }) = put {
                    record::events_lost(client.id, &gap);
                    self.spent.leave_all(lost);
                }
                client.bell.ring();
            }
            client.mailbox = Some(mailbox);
        }
        posted.event.number
    }

    /// Подписывает клиента. С `after` досказывает то, что он пропустил, пока читал снимок или был без связи;
    /// если этого уже не помнят, первым придёт разрыв. Новая подписка заменяет прежнюю.
    pub fn subscribe(
        &mut self,
        link: Link,
        wanted: &Subscribe,
        now: Now,
    ) -> Result<Subscribed, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here_mut(link)?;
        let mut mailbox = Mailbox::new(wanted.topics.clone());
        let eyes = client.eyes(&self.accounts.of(&client.standing).rights, now);
        let closed = eyes.closed_topics(&wanted.topics);
        match wanted
            .after
            .map(|after| self.stream.after(after, &wanted.topics))
        {
            None => {}
            Some(Ok(missed)) => {
                let missed = missed.into_iter();
                for posted in missed.filter(|posted| eyes.is_for_him(posted, &wanted.topics)) {
                    let put = mailbox.put(posted.clone(), self.limits.events.waiting);
                    if let Err(Overflow { gap, lost }) = put {
                        record::events_lost(link.client, &gap);
                        self.spent.leave_all(lost);
                    }
                }
            }
            Some(Err(gap)) => {
                record::events_lost(link.client, &gap);
                mailbox.start_with(gap);
            }
        }
        if !mailbox.is_empty() {
            client.bell.ring();
        }
        self.spent.leave(client.mailbox.replace(mailbox));
        Ok(Subscribed {
            event: self.stream.last(),
            closed,
        })
    }

    pub fn unsubscribe(&mut self, link: Link) -> Result<(), Refusal> {
        let mailbox = self.clients.here_mut(link)?.mailbox.take();
        self.spent.leave(mailbox);
        Ok(())
    }

    /// Отдаёт не больше `most` событий. Прочитанное из очереди уходит; если связь оборвётся раньше, чем клиент
    /// его получит, он назовёт в новой подписке последний известный ему номер.
    pub fn read_events(&mut self, link: Link, most: usize, now: Now) -> Result<Batch, Refusal> {
        self.take_events(link, most, now).map(Unread::into_batch)
    }

    /// То же, но прятать в событиях лишнее оставляет вызвавшему: большое событие при этом копируют.
    pub(crate) fn take_events(
        &mut self,
        link: Link,
        most: usize,
        now: Now,
    ) -> Result<Unread, Refusal> {
        let now = self.advance(now);
        let last = self.stream.last();
        let client = self.clients.here_mut(link)?;
        let Some(mut mailbox) = client.mailbox.take() else {
            return Err(Refusal::new(RefusalCode::NotFound).because(reasons::NOT_SUBSCRIBED));
        };
        let eyes = client.eyes(&self.accounts.of(&client.standing).rights, now);
        let batch = mailbox.read(most, &eyes, last);
        client.mailbox = Some(mailbox);
        Ok(batch)
    }

    /// Права, с которыми клиент сейчас работает.
    pub fn grants(&self, link: Link) -> Result<Vec<Grant>, Refusal> {
        let client = self.clients.here(link)?;
        let rights = &self.accounts.of(&client.standing).rights;
        Ok(rights.grants(self.now.unix_seconds))
    }

    /// Состояние для этого клиента. Снимок документа берут тут же, пока замок не отпущен.
    pub fn snapshot(&mut self, link: Link, now: Now) -> Result<Snapshot, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here(link)?;
        let rights = &self.accounts.of(&client.standing).rights;
        let eyes = client.eyes(rights, now);
        let is_owner = client.is_owner();
        let participants = self.clients.iter().filter(|_| is_owner);
        let questions = self.waiting_questions();
        Ok(Snapshot {
            event: self.stream.last(),
            grants: rights.grants(now.unix_seconds),
            jobs: self
                .jobs
                .all(now.running)
                .filter_map(|told| eyes.job(told))
                .collect(),
            leases: self.leases.of(client.id, now.running),
            questions: questions
                .filter(|question| is_owner || question.client == client.id)
                .collect(),
            refusals: client.refusals.notes(|variant| eyes.detail(variant)),
            playback: self
                .stream
                .playback()
                .filter(|(variant, _)| eyes.sees(Right::ReadProject, Some(*variant)))
                .map(|(variant, state)| (variant, state.clone()))
                .collect(),
            participants: participants
                .map(|other| {
                    let rights = &self.accounts.of(&other.standing).rights;
                    let watcher = |variant| eyes.detail(variant);
                    other.participant(rights.grants(now.unix_seconds), watcher)
                })
                .collect(),
        })
    }

    /// Рассказывает об отказе самому клиенту и владельцу. Одинаковые отказы подряд только считаются.
    pub fn publish_refusal(&mut self, cause: Cause, refusal: impl Into<ToldRefusal>, now: Now) {
        self.advance(now);
        self.note_refusal(cause, &refusal.into());
    }

    pub(super) fn note_refusal(&mut self, cause: Cause, told: &ToldRefusal) {
        record::refused(&cause, &told.refusal);
        let last = self.stream.last();
        let limits = &self.limits.clients;
        let is_worth_telling = cause
            .client
            .and_then(|id: ClientId| self.clients.get_mut(id))
            .is_none_or(|client| client.refusals.note(told, last, self.now.running, limits));
        if is_worth_telling {
            self.post(News::refused(cause, told));
        }
    }
}

/// Меняет ли эта новость то, что готовят впрок. Доля идущей работы — нет: она приходит по многу раз в секунду, и от неё ничего не стало нужнее.
fn moves_followers(body: &EventBody) -> bool {
    match body {
        EventBody::Edited { .. }
        | EventBody::Undone { .. }
        | EventBody::Reverted { .. }
        | EventBody::VariantsChanged { .. }
        | EventBody::SettingsChanged { .. } => true,
        EventBody::Job { job } => job.state.is_over(),
        _ => false,
    }
}
