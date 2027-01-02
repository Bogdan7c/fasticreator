//! Права: проверка, вопрос владельцу, отзыв.
use super::Hub;
use crate::{
    clients::{Client, Link, Standing},
    events::{Cause, News},
    owner::Answer,
    reasons, record,
    rights::{
        Basis, Because, Closed, Effective, Found, Need, Permit, Personal, RealPath, Rights, Ruling,
        Spending, Verdict, Warrant, forbidden,
    },
    time::Now,
};
use protocol::{
    ClientId, ClientRule, ConnectorId, Decision, EventBody, GestureId, Grant, JobState, Question,
    QuestionId, Refusal, RefusalCode, Right, RuledRight,
};
use std::{collections::BTreeSet, time::Duration};

impl Hub {
    /// Пробует действие на право. Если владелец просил спрашивать, задаёт ему вопрос и отвечает
    /// `needs_confirmation`: клиент пришлёт ту же просьбу, когда узнает ответ.
    pub fn authorize(&mut self, link: Link, need: &Need, now: Now) -> Result<Permit, Refusal> {
        let now = self.advance(now);
        let client = self.clients.here_mut(link)?;
        let account = self.accounts.of(&client.standing);
        let rights = Effective {
            rights: &account.rights,
            personal: &client.personal,
        };
        let verdict = rights.judge(need, now.unix_seconds, &account.spending);
        let basis = match verdict.decision {
            Decision::Allow => Ok(Basis::Grant),
            Decision::Deny => Err(verdict.refusal(need)),
            Decision::Ask => match client.questions.take(need, now.running) {
                Found::AllowedOnce => Ok(Basis::Answer),
                Found::AllowedForNow(id) => Ok(Basis::Lasting(id)),
                Found::Refused => Err(forbidden(need, reasons::OWNER_SAID_NO)),
                Found::Waiting { id, until } => {
                    return Err(needs_confirmation(need, id, until, now.running));
                }
                Found::Nothing => return Err(self.ask_owner(link.client, need)),
            },
        };
        match basis {
            Ok(basis) => {
                self.accounts.spend(&client.standing, verdict, need.bytes);
                Ok(Permit {
                    client: link.client,
                    need: need.clone(),
                    basis,
                    given_in: self.accounts.here().clone(),
                    also: Vec::new(),
                })
            }
            Err(refusal) => {
                self.note_refusal(need.cause(link.client), &(&refusal).into());
                Err(refusal)
            }
        }
    }

    /// Сверяет разрешение ещё раз: при публикации правки и при выдаче готового. Байты второй раз не
    /// считаются.
    pub fn confirm(&mut self, permit: &Permit, now: Now) -> Result<(), Refusal> {
        self.advance(now);
        match self.clients.get(permit.client) {
            Some(client) => self.honours(client, permit),
            None => Err(forbidden(&permit.need, reasons::CONNECTION_CLOSED)),
        }
    }

    /// Открыто ли это, когда ни о чём не спрашивают: что показать в списке, в сравнении, в чтении. Согласие «один раз» сюда не
    /// входит: оно дано одному делу, и не потраченное открывало бы закрытое сколько угодно раз.
    pub fn is_open(&mut self, link: Link, need: &Need, now: Now) -> Result<bool, Refusal> {
        let verdict = self.explain(link, need, now)?;
        if verdict.because != Because::OwnerAnswered {
            return Ok(verdict.decision == Decision::Allow);
        }
        let client = self.clients.here(link)?;
        let found = client.questions.look(need, self.now.running);
        Ok(matches!(found, Found::AllowedForNow(_)))
    }

    /// Разрешение на открытое право, ничего не тратя и не спрашивая. `None` — оно не открыто.
    pub(super) fn open_permit(
        &mut self,
        link: Link,
        need: &Need,
        now: Now,
    ) -> Result<Option<Permit>, Refusal> {
        let verdict = self.explain(link, need, now)?;
        let client = self.clients.here(link)?;
        let basis = match (verdict.because, verdict.decision) {
            (Because::OwnerAnswered, _) => match client.questions.look(need, self.now.running) {
                Found::AllowedForNow(id) => Basis::Lasting(id),
                _ => return Ok(None),
            },
            (_, Decision::Allow) => Basis::Grant,
            _ => return Ok(None),
        };
        Ok(Some(Permit {
            client: link.client,
            need: need.clone(),
            basis,
            given_in: self.accounts.here().clone(),
            also: Vec::new(),
        }))
    }

    /// Что ядро ответило бы и почему. Прав не тратит и владельца не спрашивает: «можно» здесь — это и согласие «один раз»,
    /// которого ещё не потратили. Поэтому право, без которого дело не сделать, спрашивают после этого всё равно.
    pub fn explain(&mut self, link: Link, need: &Need, now: Now) -> Result<Verdict, Refusal> {
        self.advance(now);
        let client = self.clients.here(link)?;
        let account = self.accounts.of(&client.standing);
        let rights = self.accounts.effective(client);
        let verdict = rights.judge(need, self.now.unix_seconds, &account.spending);
        if verdict.decision != Decision::Ask {
            return Ok(verdict);
        }
        let (decision, because) = match client.questions.look(need, self.now.running) {
            Found::AllowedOnce | Found::AllowedForNow(_) => {
                (Decision::Allow, Because::OwnerAnswered)
            }
            Found::Refused => (Decision::Deny, Because::OwnerAnswered),
            Found::Waiting { .. } | Found::Nothing => (Decision::Ask, Because::MustAsk),
        };
        Ok(Verdict {
            decision,
            because,
            ..verdict
        })
    }

    /// Открыто ли это клиенту прямо сейчас, без вопросов: [`is_open`](Self::is_open). Согласие «один раз» сюда не входит, а
    /// ушедшему нельзя ничего.
    pub fn lets(&mut self, client: ClientId, need: &Need, now: Now) -> bool {
        let link = self.clients.get(client).map(Client::link);
        link.is_some_and(|link| self.is_open(link, need, now).unwrap_or(false))
    }

    /// Владелец меняет права коннектора: всех, кто через него подключён, и тех, кто ещё придёт. Отдельного
    /// клиента ограничить нельзя: он пришёл бы заново под другим номером. Кому нужны свои права, тому заводят
    /// свой коннектор.
    ///
    /// То, что держалось на отозванном, обрывается сразу: аренды, работы, жесты, поток событий. Прежние ответы на
    /// вопросы тоже больше не действуют. Ветки, которые он назвал без проекта, — открытого: на него он и смотрит.
    pub fn set_rights(
        &mut self,
        by: Link,
        connector: &ConnectorId,
        mut rights: Rights,
        now: Now,
    ) -> Result<(), Refusal> {
        let now = self.advance(now);
        self.clients.owner(by)?;
        rights.sign(self.accounts.here());
        self.accounts.issue(connector, rights, now);
        self.apply_rights(connector, &Cause::client(by.client));
        Ok(())
    }

    /// Права, которые владелец записал в прошлый раз. Их передаёт сама сессия, когда открывается; просьбы клиентов
    /// сюда не ведут. Отказ означает, что права коннектора в этой сессии уже названы: действуют они, а не
    /// прочитанные раньше.
    pub fn load_rights(
        &mut self,
        connector: &ConnectorId,
        rights: Rights,
        now: Now,
    ) -> Result<(), Refusal> {
        let now = self.advance(now);
        self.accounts.load(connector, rights, now)?;
        self.apply_rights(connector, &Cause::kernel());
        Ok(())
    }

    /// Подписывает выдачи открытым проектом: так их и записывают.
    pub fn sign(&self, grants: &mut [Grant]) {
        let here = self.accounts.here();
        grants.iter_mut().for_each(|grant| here.sign(grant));
    }

    /// То же от имени самой программы: у неё есть вся власть над сессией, и подключение владельца ей для этого не нужно.
    pub fn set_rights_by_program(&mut self, connector: &ConnectorId, rights: Rights, now: Now) {
        let now = self.advance(now);
        self.accounts.issue(connector, rights, now);
        self.apply_rights(connector, &Cause::kernel());
    }

    /// У коннектора новые права: они действуют на всех, кто через него пришёл.
    fn apply_rights(&mut self, connector: &ConnectorId, cause: &Cause) {
        for id in self.clients.of(&Standing::Guest(connector.clone())) {
            self.apply_to(id, cause);
        }
        self.settle_up();
    }

    /// Права одного клиента переменились: прежние ответы на вопросы забыты, ему рассказано, лишнее оборвано.
    pub(super) fn apply_to(&mut self, id: ClientId, cause: &Cause) {
        let client = self.clients.get_mut(id);
        let closed = client.map(|client| client.questions.clear());
        for closed in closed.into_iter().flatten() {
            self.announce_closed(closed, id, cause.clone());
        }
        self.reconsider(id, cause.clone());
    }

    /// Дорога отзыва, одна на все случаи: права коннектора или подключения поменял владелец, кончилось разрешённое до
    /// отключения, вышел срок, вернулся урезанный. Клиенту говорят, что ему теперь можно, и обрывают лишнее.
    pub(super) fn reconsider(&mut self, id: ClientId, cause: Cause) {
        self.announce_rights(id, cause);
        self.cut_unpermitted(id);
    }

    /// Владелец решает об одном подключении: урезает его или разрешает, пока оно не отключится. Соседей того же
    /// коннектора это не задевает. Урезание достаётся и тем, кто придёт через этот коннектор позже.
    pub fn set_client_rule(
        &mut self,
        by: Link,
        client: ClientId,
        right: Right,
        rule: ClientRule,
        now: Now,
    ) -> Result<(), Refusal> {
        self.advance(now);
        self.clients.owner(by)?;
        let missing = || Refusal::new(RefusalCode::NotFound).with("client", client.0);
        let target = self.clients.get_mut(client).ok_or_else(missing)?;
        let Standing::Guest(connector) = target.standing.clone() else {
            // Владельца не урезают: окно не может запереться от самого себя.
            return Err(Refusal::new(RefusalCode::NotAllowedHere).because(reasons::OWNER_ONLY));
        };
        if rule == ClientRule::AllowWhileHere && !target.is_here() {
            return Err(
                Refusal::new(RefusalCode::NotAllowedHere).because(reasons::CONNECTION_CLOSED)
            );
        }
        target.personal.set(right, rule);
        let cap = target.personal.cap(right);
        self.accounts.tighten_newcomers(&connector, right, cap);
        self.apply_to(client, &Cause::client(by.client));
        self.settle_up();
        Ok(())
    }

    /// Ответ по каждому праву о коннекторе, с учётом уже отданного. `rights` — сложенные из списка владельца: коннектор
    /// может быть и выключен, и тогда в ядре у него прав нет, а показать их всё равно надо.
    pub fn rulings(&self, connector: &ConnectorId, mut rights: Rights) -> Vec<Ruling> {
        rights.act_in(self.accounts.here());
        let account = self.accounts.of(&Standing::Guest(connector.clone()));
        let effective = Effective {
            rights: &rights,
            personal: &Personal::default(),
        };
        rulings_of(effective, self.now.unix_seconds, &account.spending)
    }

    /// Есть ли в каждой из папок хоть что-то, что можно читать или писать. Спрашивают о самой папке: право, открытое в другой, об этой ничего не говорит.
    pub fn open_folders(&self, mut rights: Rights, folders: &[RealPath]) -> Vec<bool> {
        rights.act_in(self.accounts.here());
        let effective = Effective {
            rights: &rights,
            personal: &Personal::default(),
        };
        let now = self.now.unix_seconds;
        let is_open = |folder| {
            let mut files = [Right::ReadFiles, Right::WriteFiles].into_iter();
            files.any(|right| effective.opens_in(right, folder, now))
        };
        folders.iter().map(is_open).collect()
    }

    /// То же о подключённой программе: с решениями о ней самой.
    pub fn client_rulings(&self, by: Link, client: ClientId) -> Result<Vec<Ruling>, Refusal> {
        self.clients.owner(by)?;
        let missing = || Refusal::new(RefusalCode::NotFound).with("client", client.0);
        let client = self.clients.get(client).ok_or_else(missing)?;
        let account = self.accounts.of(&client.standing);
        let effective = self.accounts.effective(client);
        Ok(rulings_of(
            effective,
            self.now.unix_seconds,
            &account.spending,
        ))
    }

    /// Чем урезаны новые подключения коннектора.
    pub fn newcomer_rules(
        &self,
        by: Link,
        connector: &ConnectorId,
    ) -> Result<Vec<RuledRight>, Refusal> {
        self.clients.owner(by)?;
        Ok(self.accounts.newcomer_rules(connector))
    }

    /// Владелец снимает урезание с будущих подключений. Нынешние остаются при своём.
    pub fn lift_newcomers(
        &mut self,
        by: Link,
        connector: &ConnectorId,
        now: Now,
    ) -> Result<(), Refusal> {
        self.advance(now);
        self.clients.owner(by)?;
        self.accounts.lift_newcomers(connector);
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
            let lasts = client
                .questions
                .answer(question, answer, now.running, kept)?;
            Some((client.id, lasts))
        });
        let Some((client, lasts)) = asked else {
            return Err(Refusal::new(RefusalCode::NotFound).with("question", question.0));
        };
        let decision = match answer {
            Answer::Once | Answer::For(_) => Decision::Allow,
            Answer::No => Decision::Deny,
        };
        record::answered(client, question, decision == Decision::Allow);
        self.notice_opened_topics(client);
        let body = EventBody::Answered {
            question,
            to: client,
            decision,
            expires_in_ms: Some(milliseconds(lasts)),
        };
        self.post(News::new(Cause::client(by.client), body));
        Ok(())
    }

    /// Ответ на срок мог открыть тему подписки: без этой отметки конец срока её не отозвал бы.
    fn notice_opened_topics(&mut self, id: ClientId) {
        let now = self.now;
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        if let Some(mut mailbox) = client.mailbox.take() {
            mailbox.notice_opened(&client.eyes(self.accounts.effective(client), now));
            client.mailbox = Some(mailbox);
        }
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

    /// Разрешение, по которому жест начали. Владельца о жесте спрашивают один раз, и подтверждают его по тому же ответу.
    pub fn permit_of_gesture(&self, link: Link, gesture: GestureId) -> Option<&Permit> {
        let client = self.clients.here(link).ok()?;
        client.gestures.get(&gesture)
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

    /// Сессия сняла жест сама: пересчитать его не вышло.
    pub fn drop_gesture(&mut self, client: ClientId, gesture: GestureId) {
        if let Some(client) = self.clients.get_mut(client) {
            client.gestures.remove(&gesture);
        }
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

    /// Вопрос закрыт без ответа, или данное разрешение закончилось.
    pub(super) fn announce_closed(&mut self, closed: Closed, to: ClientId, cause: Cause) {
        let body = match closed {
            Closed::Unanswered(question) => {
                record::answered(to, question, false);
                EventBody::Answered {
                    question,
                    to,
                    decision: Decision::Deny,
                    expires_in_ms: None,
                }
            }
            Closed::Ended(question) => {
                record::answer_ended(to, question);
                EventBody::AnswerEnded { question, to }
            }
        };
        self.post(News::new(cause, body));
    }

    pub(super) fn announce_rights(&mut self, of: ClientId, cause: Cause) {
        let Some(client) = self.clients.get(of) else {
            return;
        };
        let rights = self.accounts.effective(client);
        let grants = rights.grants(self.now.unix_seconds);
        record::rights_changed(of);
        self.post(News::new(cause, EventBody::RightsChanged { of, grants }));
    }

    /// Выдачам вышел срок, или часы поправили и он снова не вышел: рассказывает об этом и обрывает лишнее.
    pub(super) fn close_changed_rights(&mut self) {
        for standing in self.accounts.take_changed(self.now) {
            for client in self.clients.of(&standing) {
                self.reconsider(client, Cause::kernel());
            }
        }
    }

    pub(super) fn close_overdue_questions(&mut self) {
        let now = self.now.running;
        let overdue = self.clients.iter_mut().flat_map(|client| {
            let id = client.id;
            let closed = client.questions.drop_overdue(now);
            closed.into_iter().map(move |closed| (closed, id))
        });
        let overdue: Vec<(Closed, ClientId)> = overdue.collect();
        let mut ended = BTreeSet::new();
        for (closed, client) in overdue {
            if matches!(closed, Closed::Ended(_)) {
                ended.insert(client);
            }
            self.announce_closed(closed, client, Cause::kernel());
        }
        // Вышел срок ответа — это отзыв: то, что на нём держалось, обрывается той же дорогой. Выдачи не менялись, поэтому о них
        // не рассказывают: весть о конце ответа уже ушла.
        for client in ended {
            self.cut_unpermitted(client);
        }
    }

    /// Обрывает всё, на что у клиента больше нет права: подписку с непрочитанным, жесты, аренды и работы.
    fn cut_unpermitted(&mut self, id: ClientId) {
        let now = self.now;
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        if let Some(mut mailbox) = client.mailbox.take() {
            let eyes = client.eyes(self.accounts.effective(client), now);
            self.spent.leave_all(mailbox.revoke(&eyes));
            client.mailbox = Some(mailbox);
        }
        let account = self.accounts.of(&client.standing);
        let rights = Effective {
            rights: &account.rights,
            personal: &client.personal,
        };
        let questions = &client.questions;
        let honours = |permit: &Permit| rights.holds(permit, questions, now);
        let dropped = client
            .gestures
            .extract_if(.., |_, permit| honours(permit).is_err());
        self.dropped_gestures
            .extend(dropped.map(|(gesture, _)| (id, gesture)));
        self.leases
            .end_without_right(id, |permit| honours(permit).is_ok());
        for warrant in &client.warrants {
            if honours(warrant.permit()).is_err() {
                warrant.void();
            }
        }
        client.warrants.retain(Warrant::is_held);
        // Работа держится на праве того, кто о ней просил, заказывал ли он её сам или служба продолжает за него.
        self.jobs.stop_where(now.running, |job| {
            let permit = job.permit.filter(|permit| permit.client == id)?;
            let refusal = honours(permit).err()?;
            Some(JobState::Failed { refusal })
        });
    }
}

fn rulings_of(effective: Effective<'_>, unix_seconds: u64, spent: &Spending) -> Vec<Ruling> {
    let of_right = |right: &Right| effective.ruling(*right, unix_seconds, spent);
    Right::ALL.iter().map(of_right).collect()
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
        action: need.deed.as_ref().map(|deed| deed.name().to_owned()),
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
