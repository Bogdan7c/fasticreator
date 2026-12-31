//! Вход для чужого клиента: подключение и разбор просьбы. Своих правил здесь нет: просьбу отдают общему пути, а его итог
//! переводят в ответ.
use super::{Session, lock::shielded, sent::Step};
use crate::{
    bell::Ear,
    clients::{Arrival, Link, Welcomed},
    detail::ToldRefusal,
    events::{Batch as EventBatch, Cause, Unread},
    operations::Fingerprint,
    owner::Answer,
    reasons,
    rights::{Rights, Ruling},
};
use document::editor::Direction;
use protocol::{
    ClientId, ClientRule, ConnectorId, Event, Job, JobId, Limits, Question as Asked, QuestionId,
    Refusal, RefusalCode, Request, RequestId, Right, RuledRight, ServerMessage, Told, Value,
    Welcome,
};

/// Клиента пустили.
pub struct Joined {
    pub link: Link,
    pub welcomed: Welcomed,
    pub welcome: Welcome,
    /// Будит, когда клиенту есть что прочитать.
    pub ear: Ear,
}

impl Session {
    /// Пускает клиента. Чей он, решает адаптер по каналу, который сам проверил, а не сам клиент.
    pub fn connect(&self, arrival: Arrival) -> Result<Joined, Refusal> {
        let (_, print) = self.capabilities();
        let print = print.to_owned();
        let joined = self.within(|inside, now| {
            let connected = inside.hub.connect(arrival, now)?;
            let link = connected.link;
            inside.author_of(link)?;
            if !inside.is_owner(link) {
                // С этого мига у документа есть чужие: прежние версии и записи кому-то нужны.
                for (_, branch) in inside.branches.each_mut() {
                    branch.editor.begin_sharing();
                }
            }
            let hub = inside.hub.limits();
            let limits = Limits {
                largest_message_bytes: inside.limits.largest_message_bytes,
                largest_piece_bytes: inside.limits.largest_piece_bytes.get(),
                commands_in_edit: inside.limits.commands_in_edit,
                requests_at_once: inside.limits.requests_at_once,
                events_waiting: u32::try_from(hub.events.waiting.get()).unwrap_or(u32::MAX),
                operations_kept_s: hub.operations.kept_for.as_secs(),
            };
            let welcome = Welcome {
                version: connected.version,
                session: inside.hub.session().clone(),
                client: link.client(),
                project: inside.world.project.clone(),
                event: inside.hub.last_event(),
                grants: inside.hub.grants(link)?,
                deliveries: connected.deliveries,
                limits,
                capabilities: print,
            };
            Ok::<_, Refusal>(Joined {
                link,
                welcomed: connected.welcomed,
                welcome,
                ear: connected.ear,
            })
        })?;
        self.tidy();
        Ok(joined)
    }

    /// Связь закончилась. Жест снят, аренды вернулись, работы — как велено при заказе.
    pub fn disconnect(&self, link: Link) {
        self.within(|inside, now| inside.hub.disconnect(link, now));
        self.tidy();
    }

    /// Собеседник закрыл связь со своей стороны и ответов не услышит, хотя присланное им ещё исполняют: кадры и звук для него
    /// бросают сразу, не дожидаясь [`disconnect`](Self::disconnect).
    pub fn stop_delivering(&self, link: Link) {
        self.within(|inside, now| inside.hub.stop_delivering(link, now));
        self.tidy();
    }

    /// Владелец отключает клиента насовсем.
    pub fn expel(&self, by: Link, client: ClientId) -> Result<(), Refusal> {
        let done = self.within(|inside, now| inside.hub.expel(by, client, now));
        self.tidy();
        done
    }

    /// Владелец урезает одно подключение или разрешает ему, пока оно не отключится.
    pub fn set_client_rule(
        &self,
        by: Link,
        client: ClientId,
        right: Right,
        rule: ClientRule,
    ) -> Result<(), Refusal> {
        let done =
            self.within(|inside, now| inside.hub.set_client_rule(by, client, right, rule, now));
        self.tidy();
        done
    }

    /// Что выходит подключённой программе по каждому праву, с решениями владельца о ней самой.
    pub fn client_rulings(&self, by: Link, client: ClientId) -> Result<Vec<Ruling>, Refusal> {
        self.within(|inside, _| inside.hub.client_rulings(by, client))
    }

    /// Чем урезаны новые подключения коннектора.
    pub fn newcomer_rules(
        &self,
        by: Link,
        connector: &ConnectorId,
    ) -> Result<Vec<RuledRight>, Refusal> {
        self.within(|inside, _| inside.hub.newcomer_rules(by, connector))
    }

    pub fn lift_newcomers(&self, by: Link, connector: &ConnectorId) -> Result<(), Refusal> {
        self.within(|inside, now| inside.hub.lift_newcomers(by, connector, now))
    }

    /// Отдаёт не больше `most` событий.
    pub fn read_events(&self, link: Link, most: usize) -> Result<EventBatch, Refusal> {
        let unread = self.within(|inside, now| inside.hub.take_events(link, most, now));
        unread.map(Unread::into_batch)
    }

    pub fn ear(&self, link: Link) -> Result<Ear, Refusal> {
        self.within(|inside, _| inside.hub.ear(link))
    }

    /// Вопросы, на которые владелец ещё не ответил.
    pub fn questions(&self, by: Link) -> Result<Vec<Asked>, Refusal> {
        self.within(|inside, now| inside.hub.questions(by, now))
    }

    pub fn answer(&self, by: Link, question: QuestionId, answer: Answer) -> Result<(), Refusal> {
        self.within(|inside, now| inside.hub.answer(by, question, answer, now))
    }

    /// Владелец меняет права коннектора. То, что держалось на отозванном, обрывается сразу.
    pub fn set_rights(
        &self,
        by: Link,
        connector: &ConnectorId,
        rights: Rights,
    ) -> Result<(), Refusal> {
        self.within(|inside, now| inside.hub.set_rights(by, connector, rights, now))
    }

    pub fn job(&self, link: Link, job: JobId) -> Result<Job, Refusal> {
        self.within(|inside, now| inside.hub.job(link, job, now))
    }

    pub fn cancel_job(&self, link: Link, job: JobId) -> Result<(), Refusal> {
        self.within(|inside, now| inside.hub.cancel_job(link, job, now))
    }

    /// Отвечает на просьбу чужого клиента, какой бы она ни была. Упавший по дороге код становится отказом: документ и другие
    /// клиенты его не замечают.
    pub fn handle(&self, link: Link, id: RequestId, request: Request) -> ServerMessage {
        let answer = shielded(|| self.answer_to(link, id, request));
        let answer = answer.and_then(|answer| answer);
        answer.unwrap_or_else(|refusal| ServerMessage::Refused {
            id: Some(id),
            refusal,
        })
    }

    fn answer_to(
        &self,
        link: Link,
        id: RequestId,
        request: Request,
    ) -> Result<ServerMessage, Refusal> {
        // Отпечаток снимают с просьбы целиком: повтор под тем же ключом обязан быть тем же до последнего поля.
        let fingerprint = Fingerprint::of(&request)?;
        let receipt = |receipt| ServerMessage::Receipt { id, receipt };
        let done = |output| ServerMessage::Done { id, output };
        Ok(match request {
            Request::Capabilities => {
                self.within(|inside, _| inside.hub.standing(link).map(drop))?;
                ServerMessage::Capabilities {
                    id,
                    list: self.capabilities().0.to_vec(),
                    reasons: reasons::dictionary(),
                }
            }
            Request::Availability(ask) => {
                let (revision, list) = self.told(link, self.availability(link, &ask))?;
                ServerMessage::Availability { id, revision, list }
            }
            Request::Situation => {
                let situation = Box::new(self.situation(link)?);
                ServerMessage::Situation { id, situation }
            }
            Request::Read(read) => {
                let page = self.told(link, self.read(link, &read))?;
                ServerMessage::Page { id, page }
            }
            Request::Edit(edit) => receipt(self.edit(link, edit, fingerprint)?),
            Request::Undo {
                operation,
                variant,
                expected,
            } => {
                let step = Step {
                    operation,
                    variant,
                    expected,
                    direction: Direction::Back,
                };
                receipt(self.step(link, step, fingerprint)?)
            }
            Request::Redo {
                operation,
                variant,
                expected,
            } => {
                let step = Step {
                    operation,
                    variant,
                    expected,
                    direction: Direction::Forward,
                };
                receipt(self.step(link, step, fingerprint)?)
            }
            Request::Gesture(step) => self.gesture(link, id, step, fingerprint)?,
            Request::Act(action) => done(self.act_on(link, &action, fingerprint)?),
            Request::Subscribe(wanted) => {
                let subscribed =
                    self.within(|inside, now| inside.hub.subscribe(link, &wanted, now))?;
                ServerMessage::Subscribed {
                    id,
                    event: subscribed.event,
                    closed: subscribed.closed,
                }
            }
            Request::Unsubscribe => {
                self.within(|inside, _| inside.hub.unsubscribe(link))?;
                done(Value::Null)
            }
            Request::Acquire {
                resource,
                input,
                place,
            } => {
                let lease = self.told(link, self.acquire(link, &resource, &input, &place))?;
                ServerMessage::Lease { id, lease }
            }
            Request::Release { resource } => {
                self.within(|inside, now| inside.hub.release(link, resource, now))?;
                done(Value::Null)
            }
            Request::Fetch { resource, offset } => {
                let piece = self.told(link, self.fetch(link, resource, offset))?;
                ServerMessage::Piece {
                    id,
                    resource,
                    offset: piece.offset,
                    total: piece.total,
                    bytes: piece.bytes,
                }
            }
            // Просьба новее этого ядра. Молчать о ней нельзя.
            _ => return Err(Refusal::new(RefusalCode::UnknownOperation)),
        })
    }

    /// Отказ на просьбу без ключа: рассказать о нём есть кому, а запоминать нечего. Об отказах в праве ядро рассказало само, а
    /// оборванному подключению рассказывать не о чем.
    pub(super) fn told<T>(&self, link: Link, answer: Result<T, Refusal>) -> Result<T, Refusal> {
        answer.inspect_err(|refusal| {
            let is_about_link = refusal.reason.as_deref() == Some(reasons::CONNECTION_CLOSED);
            if refusal.missing_right.is_none() && !is_about_link {
                let told = ToldRefusal::from(refusal);
                self.within(|inside, now| {
                    let cause = Cause::client(link.client());
                    inside.hub.publish_refusal(cause, told, now);
                });
            }
        })
    }
}

impl EventBatch {
    /// То же сообщениями канала: разрыв, события и место, до которого клиенту рассказано всё.
    pub fn into_messages(self) -> Vec<ServerMessage> {
        let gap = self.gap.map(ServerMessage::Gap);
        let events = self.events.into_iter();
        let events = events.map(|event| ServerMessage::Event(Event::clone(&event)));
        let told = Told {
            up_to: self.told_up_to,
            thinned: self.thinned,
        };
        gap.into_iter()
            .chain(events)
            .chain([ServerMessage::Told(told)])
            .collect()
    }
}
