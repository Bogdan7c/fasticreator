//! Права: проверка, вопрос владельцу, отзыв.
use super::Hub;
use crate::{
    clients::Link,
    events::{Cause, News},
    owner::Answer,
    reasons, record,
    rights::{Basis, Because, Found, Need, Permit, Rights, Spending, Verdict, forbidden},
    time::Now,
};
use protocol::{
    ClientId, Decision, EventBody, GestureId, JobState, Question, QuestionId, Refusal, RefusalCode,
};
use std::time::Duration;

impl Hub {
    /// Пробует действие на право. Если владелец просил спрашивать, задаёт ему вопрос и отвечает
    /// `needs_confirmation`: клиент пришлёт ту же просьбу, когда узнает ответ.
    pub fn authorize(&mut self, link: Link, need: &Need, now: Now) -> Result<Permit, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here_mut(link)?;
        let spent = self.spending.entry(client.standing.clone()).or_default();
        let verdict = client.rights.judge(need, now.unix_seconds, spent);
        let basis = match verdict.decision {
            Decision::Allow => Ok(Basis::Grant),
            Decision::Deny => Err(verdict.refusal(need)),
            Decision::Ask => match client.questions.take(need, now.running) {
                Found::AllowedOnce | Found::AllowedForNow => Ok(Basis::Answer),
                Found::Refused => Err(forbidden(need, reasons::OWNER_SAID_NO)),
                Found::Waiting { id, until } => {
                    return Err(needs_confirmation(need, id, until, now.running));
                }
                Found::Nothing => return Err(self.ask_owner(link.client, need)),
            },
        };
        match basis {
            Ok(basis) => {
                client.rights.spend(verdict, need.bytes, spent);
                Ok(Permit {
                    client: link.client,
                    need: need.clone(),
                    basis,
                })
            }
            Err(refusal) => {
                self.note_refusal(need.cause(link.client), &refusal);
                Err(refusal)
            }
        }
    }

    /// Сверяет разрешение ещё раз: при публикации правки и при выдаче готового. Байты второй раз не
    /// считаются.
    pub fn confirm(&mut self, permit: &Permit, now: Now) -> Result<(), Refusal> {
        let now = self.advance(now);
        match self.clients.get(permit.client) {
            Some(client) => client.honours(permit, now),
            None => Err(forbidden(&permit.need, reasons::CONNECTION_CLOSED)),
        }
    }

    /// Что ядро ответило бы и почему. Прав не тратит и владельца не спрашивает.
    pub fn explain(&mut self, link: Link, need: &Need, now: Now) -> Result<Verdict, Refusal> {
        self.advance(now);
        let client = self.clients.here(link)?;
        let nothing = Spending::default();
        let spent = self.spending.get(&client.standing).unwrap_or(&nothing);
        let verdict = client.rights.judge(need, self.now.unix_seconds, spent);
        if verdict.decision != Decision::Ask {
            return Ok(verdict);
        }
        let (decision, because) = match client.questions.look(need, self.now.running) {
            Found::AllowedOnce | Found::AllowedForNow => (Decision::Allow, Because::OwnerAnswered),
            Found::Refused => (Decision::Deny, Because::OwnerAnswered),
            Found::Waiting { .. } | Found::Nothing => (Decision::Ask, Because::MustAsk),
        };
        Ok(Verdict {
            decision,
            because,
            ..verdict
        })
    }

    /// Владелец меняет права клиента. То, что держалось на отозванном, обрывается сразу: аренды, работы,
    /// жесты, поток событий. Прежние ответы на вопросы тоже больше не действуют.
    pub fn set_rights(
        &mut self,
        by: Link,
        client: ClientId,
        rights: Rights,
        now: Now,
    ) -> Result<(), Refusal> {
        self.advance(now);
        self.clients.owner(by)?;
        let Some(subject) = self.clients.get_mut(client) else {
            return Err(Refusal::new(RefusalCode::NotFound).with("client", client.0));
        };
        subject.rights = rights;
        let cause = Cause::client(by.client);
        for question in subject.questions.clear() {
            self.announce_answer(question, client, Decision::Deny, cause.clone());
        }
        self.announce_rights(client, cause);
        self.cut_unpermitted(client);
        self.settle_up();
        Ok(())
    }

    /// Ответ владельца. Разрешение действует ровно на то, о чём спросили.
    pub fn answer(
        &mut self,
        by: Link,
        question: QuestionId,
        answer: Answer,
        now: Now,
    ) -> Result<(), Refusal> {
        let now = self.advance(now);
        self.clients.owner(by)?;
        let kept = self.limits.questions.answer_kept;
        let asked = self.clients.iter_mut().find_map(|client| {
            let is_his = client.questions.answer(question, answer, now.running, kept);
            is_his.then_some(client.id)
        });
        let Some(client) = asked else {
            return Err(Refusal::new(RefusalCode::NotFound).with("question", question.0));
        };
        let decision = match answer {
            Answer::Once | Answer::For(_) => Decision::Allow,
            Answer::No => Decision::Deny,
        };
        self.announce_answer(question, client, decision, Cause::client(by.client));
        Ok(())
    }

    /// Вопросы, на которые ещё ждут ответа: для порта [`OwnerDecisions`](crate::OwnerDecisions).
    pub fn questions(&mut self, by: Link, now: Now) -> Result<Vec<Question>, Refusal> {
        self.advance(now);
        self.clients.owner(by)?;
        Ok(self.waiting_questions().collect())
    }

    pub(super) fn waiting_questions(&self) -> impl Iterator<Item = Question> {
        self.clients.iter().flat_map(|client| {
            let waiting = client.questions.waiting(self.now.running);
            waiting.map(|(id, need, until)| describe(id, client.id, need, until, self.now.running))
        })
    }

    /// Клиент начал жест. Саму пробу хранит сессия, ядро помнит, чья она и по какому праву.
    pub fn begin_gesture(
        &mut self,
        gesture: GestureId,
        permit: Permit,
        now: Now,
    ) -> Result<(), Refusal> {
        self.confirm(&permit, now)?;
        let most = self.limits.clients.gestures;
        let client = self
            .clients
            .get_mut(permit.client)
            .filter(|client| client.is_here())
            .ok_or_else(|| forbidden(&permit.need, reasons::CONNECTION_CLOSED))?;
        if client.gestures.contains_key(&gesture) {
            return Err(Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::GESTURE_EXISTS)
                .with("gesture", gesture.0));
        }
        if client.gestures.len() >= most {
            return Err(Refusal::new(RefusalCode::Busy)
                .because(reasons::TOO_MANY_GESTURES)
                .with("most", most));
        }
        client.gestures.insert(gesture, permit);
        Ok(())
    }

    /// Клиент закончил жест: подтвердил или отменил. Разрешение возвращается, чтобы сверить его при публикации.
    /// `not_found` — жест уже сняли, подтверждать нечего.
    pub fn end_gesture(&mut self, link: Link, gesture: GestureId) -> Result<Permit, Refusal> {
        let client = self.clients.here_mut(link)?;
        client
            .gestures
            .remove(&gesture)
            .ok_or_else(|| Refusal::new(RefusalCode::NotFound).with("gesture", gesture.0))
    }

    fn ask_owner(&mut self, client: ClientId, need: &Need) -> Refusal {
        let limits = &self.limits.questions;
        let now = self.now.running;
        let Some(asker) = self.clients.get_mut(client) else {
            return forbidden(need, reasons::CONNECTION_CLOSED);
        };
        if asker.questions.waiting(now).count() >= limits.waiting {
            return Refusal::new(RefusalCode::Busy)
                .because(reasons::TOO_MANY_QUESTIONS)
                .with("most", limits.waiting);
        }
        self.last_question += 1;
        let id = QuestionId(self.last_question);
        let until = now.saturating_add(limits.answer_within);
        asker.questions.ask(id, need.clone(), until);
        record::asked(client, id);
        let question = Box::new(describe(id, client, need, until, now));
        self.post(News::new(need.cause(client), EventBody::Asked { question }));
        needs_confirmation(need, id, until, now)
    }

    pub(super) fn announce_answer(
        &mut self,
        question: QuestionId,
        to: ClientId,
        decision: Decision,
        cause: Cause,
    ) {
        record::answered(to, question, decision == Decision::Allow);
        let body = EventBody::Answered {
            question,
            to,
            decision,
        };
        self.post(News::new(cause, body));
    }

    pub(super) fn announce_rights(&mut self, of: ClientId, cause: Cause) {
        let Some(client) = self.clients.get(of) else {
            return;
        };
        let grants = client.rights.grants();
        record::rights_changed(of);
        self.post(News::new(cause, EventBody::RightsChanged { of, grants }));
    }

    pub(super) fn drop_expired_rights(&mut self) {
        let unix_seconds = self.now.unix_seconds;
        let changed = self.clients.iter_mut().filter_map(|client| {
            let is_changed = client.rights.drop_expired(unix_seconds);
            is_changed.then_some(client.id)
        });
        let changed: Vec<ClientId> = changed.collect();
        for client in changed {
            self.announce_rights(client, Cause::kernel());
            self.cut_unpermitted(client);
        }
    }

    pub(super) fn close_overdue_questions(&mut self) {
        let now = self.now.running;
        let overdue = self.clients.iter_mut().flat_map(|client| {
            let id = client.id;
            let unanswered = client.questions.drop_overdue(now);
            unanswered.into_iter().map(move |question| (question, id))
        });
        let overdue: Vec<(QuestionId, ClientId)> = overdue.collect();
        for (question, client) in overdue {
            self.announce_answer(question, client, Decision::Deny, Cause::kernel());
        }
    }

    /// Обрывает всё, на что у клиента больше нет права.
    pub(super) fn cut_unpermitted(&mut self, id: ClientId) {
        let now = self.now;
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        let gestures = std::mem::take(&mut client.gestures);
        let (kept, dropped) = gestures
            .into_iter()
            .partition(|(_, permit)| client.honours(permit, now).is_ok());
        client.gestures = kept;
        let dropped: std::collections::BTreeMap<GestureId, Permit> = dropped;
        self.dropped_gestures
            .extend(dropped.into_keys().map(|gesture| (id, gesture)));
        let client = &*client;
        self.leases
            .end_without_right(id, |permit| client.honours(permit, now).is_ok());
        self.jobs.stop_where(now.running, |job| {
            let permit = job.permit.filter(|_| job.owner == Some(id))?;
            let refusal = client.honours(permit, now).err()?;
            Some(JobState::Failed { refusal })
        });
    }
}

fn describe(
    id: QuestionId,
    client: ClientId,
    need: &Need,
    until: Duration,
    now: Duration,
) -> Question {
    let path = need.path.as_ref();
    Question {
        id,
        client,
        right: need.right,
        variant: need.variant,
        path: path.map(|path| path.as_path().display().to_string()),
        bytes: need.bytes,
        expires_in_ms: milliseconds(until.saturating_sub(now)),
    }
}

fn needs_confirmation(need: &Need, id: QuestionId, until: Duration, now: Duration) -> Refusal {
    Refusal {
        missing_right: Some(need.right),
        ..Refusal::new(RefusalCode::NeedsConfirmation)
            .because(reasons::OWNER_ASKED)
            .with("question", id.0)
            .with("expires_in_ms", milliseconds(until.saturating_sub(now)))
    }
}

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}
