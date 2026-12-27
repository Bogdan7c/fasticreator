//! Вход для чужого клиента: разбирает просьбу, отдаёт общему пути и переводит итог в ответ. Своих правил здесь нет.
use super::{
    Session,
    disputes::{overtaken, refusal_of},
    gestures::{Commit, Show, lost},
    history::{Disputed, Turn},
    lock::shielded,
    package::{Carried, Entry, Halt, Means, Name, Order, Unready, awaiting},
    sent::{Faulty, run_sent},
    state::Wanted,
};
use crate::{
    bell::Ear,
    clients::{Arrival, Link, Welcomed},
    events::{Batch as EventBatch, Cause},
    operations::{Fingerprint, Reply},
    owner::Answer,
    reasons,
    rights::{Need, Rights},
    time::Now,
};
use document::{
    editor::{Direction, GestureOutcome, Unprepared},
    model::project::Place,
};
use operations::{PackageFault, Unborn, unit_of};
use protocol::{
    Action, ClientId, ConnectorId, Edit, EditMode, Event, GestureStep, Job, JobId, Limits,
    Question as Asked, QuestionId, Receipt, Refusal, RefusalCode, Request, RequestId, Revision,
    ServerMessage, Told, Value, VariantId, Welcome,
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
                inside.editor.begin_sharing();
            }
            let hub = inside.hub.limits();
            let limits = Limits {
                largest_message_bytes: inside.limits.largest_message_bytes,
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

    /// Владелец отключает клиента насовсем.
    pub fn expel(&self, by: Link, client: ClientId) -> Result<(), Refusal> {
        let done = self.within(|inside, now| inside.hub.expel(by, client, now));
        self.tidy();
        done
    }

    /// Отдаёт не больше `most` событий.
    pub fn read_events(&self, link: Link, most: usize) -> Result<EventBatch, Refusal> {
        self.within(|inside, now| inside.hub.read_events(link, most, now))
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
                let list = self.capabilities().0.to_vec();
                ServerMessage::Capabilities { id, list }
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
            Request::Edit(edit) => receipt(self.edit(link, &edit, fingerprint)?),
            Request::Undo {
                operation,
                variant,
                expected,
            } => {
                let name = Name::Given(operation, fingerprint);
                receipt(self.step(link, &name, variant, expected, Direction::Back)?)
            }
            Request::Redo {
                operation,
                variant,
                expected,
            } => {
                let name = Name::Given(operation, fingerprint);
                receipt(self.step(link, &name, variant, expected, Direction::Forward)?)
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
            // Просьба новее этого ядра. Молчать о ней нельзя.
            _ => return Err(Refusal::new(RefusalCode::UnknownOperation)),
        })
    }

    /// Отказ на просьбу без ключа: рассказать о нём есть кому, а запоминать нечего. Об отказах в праве ядро рассказало само.
    fn told<T>(&self, link: Link, answer: Result<T, Refusal>) -> Result<T, Refusal> {
        answer.inspect_err(|refusal| {
            if refusal.missing_right.is_none() {
                self.within(|inside, now: Now| {
                    let cause = Cause::client(link.client());
                    inside.hub.publish_refusal(cause, refusal, now);
                });
            }
        })
    }

    fn edit(&self, link: Link, edit: &Edit, fingerprint: Fingerprint) -> Result<Receipt, Refusal> {
        let name = Name::Given(edit.operation.clone(), fingerprint);
        let (place, needs) = match self.address_and_needs(edit) {
            Ok(ready) => ready,
            Err(refusal) => {
                let based_on = Some(edit.expected);
                return Err(self.close_refused(link, &name, based_on, refusal, None));
            }
        };
        let order = Order {
            link,
            name,
            place,
            expected: Some(edit.expected),
            mode: edit.mode,
            means: Means::Known(needs),
            entry: Entry::Own,
            label: edit.label.clone(),
        };
        let done = self.carry_out(
            &order,
            |stand| {
                let reads = edit.reads.iter().enumerate();
                let reads = reads.map(|(at, unit)| {
                    let refused = |fault| in_reads(at, Refusal::from(fault));
                    unit_of(unit, stand.document()).map_err(refused)
                });
                reads.collect()
            },
            |batch| run_sent(batch, &edit.commands),
            |stand, ready, account| {
                let snapshots = (stand.current(), ready.document());
                let report = account.report(snapshots, ready.change(), super::MAIN);
                match edit.mode {
                    EditMode::Apply => report,
                    EditMode::DryRun => {
                        Unborn::between(stand.current(), ready.document()).report(report)
                    }
                }
            },
        );
        match done {
            Ok(Carried { receipt, .. }) => Ok(receipt),
            Err(Halt::Repeated(reply)) => receipt_of(*reply),
            Err(Halt::Told(refusal)) => Err(refusal),
            Err(Halt::Refused(refusal)) => Err(self.close_edit(&order, refusal, None)),
            Err(Halt::Failed(unready)) => Err(self.close_unready(&order, edit, *unready)),
        }
    }

    fn address_and_needs(&self, edit: &Edit) -> Result<(Place, Vec<Need>), Refusal> {
        let place = super::reads::address(&edit.place)?;
        let most = self.within(|inside, _| inside.limits.commands_in_edit);
        if edit.commands.len() > most as usize {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(reasons::TOO_MANY_COMMANDS)
                .in_field("commands")
                .with("most", most));
        }
        Ok((place, self.needs_of_commands(&edit.commands)?))
    }

    fn close_unready(&self, order: &Order, edit: &Edit, unready: Unready<Box<Faulty>>) -> Refusal {
        let Unready {
            why,
            sight,
            operation,
            unborn,
        } = unready;
        let fault = |fault: PackageFault| {
            let refusal = Refusal::from(fault.of(&edit.commands));
            unborn.refusal(refusal)
        };
        match why {
            Unprepared::Refused(faulty) => {
                let wanted = Wanted::Edit {
                    place: order.place,
                    commands: edit.commands.clone(),
                };
                let Faulty {
                    fault: own,
                    questions,
                } = *faulty;
                let refusal = fault(own);
                let waits = refusal.code == RefusalCode::NotReady;
                let awaited = waits.then(|| awaiting(order.link, &operation, wanted, questions));
                self.close_edit(order, refusal, awaited.flatten())
            }
            Unprepared::Conflict(conflict) => {
                self.close_edit(order, refusal_of(&conflict, &sight), None)
            }
            Unprepared::Overtaken { conflict, refusal } => {
                let refusal = overtaken(fault(refusal.fault), &conflict, &sight);
                self.close_edit(order, refusal, None)
            }
        }
    }

    /// Отказ пробному прогону ключа не занимает: под ним ещё придёт сама правка.
    fn close_edit(
        &self,
        order: &Order,
        refusal: Refusal,
        awaited: Option<super::state::Awaited>,
    ) -> Refusal {
        match order.mode {
            EditMode::Apply => {
                self.close_refused(order.link, &order.name, order.expected, refusal, awaited)
            }
            EditMode::DryRun => refusal,
        }
    }

    fn step(
        &self,
        link: Link,
        name: &Name,
        variant: VariantId,
        expected: Revision,
        direction: Direction,
    ) -> Result<Receipt, Refusal> {
        let close = |refusal| self.close_refused(link, name, Some(expected), refusal, None);
        super::check_variant(variant).map_err(close)?;
        let turn = Turn {
            link,
            name,
            expected: Some(expected),
            direction,
        };
        match self.turn(&turn) {
            Ok(Carried { receipt, .. }) => Ok(receipt),
            Err(Halt::Repeated(reply)) => receipt_of(*reply),
            Err(Halt::Told(refusal)) => Err(refusal),
            Err(Halt::Refused(refusal)) => Err(close(refusal)),
            Err(Halt::Failed(disputed)) => {
                let Disputed { conflict, sight } = *disputed;
                Err(close(refusal_of(&conflict, &sight)))
            }
        }
    }

    fn gesture(
        &self,
        link: Link,
        id: RequestId,
        step: GestureStep,
        fingerprint: Fingerprint,
    ) -> Result<ServerMessage, Refusal> {
        let preview = |preview| ServerMessage::Preview { id, preview };
        Ok(match step {
            GestureStep::Begin { gesture, place } => {
                preview(self.told(link, self.begin_gesture_of(link, gesture, &place))?)
            }
            GestureStep::Show {
                gesture,
                number,
                commands,
            } => {
                let show = Show {
                    gesture,
                    number,
                    commands: &commands,
                    fingerprint,
                };
                // Отказ в пробе видит тот, кто её прислал. Их бывает по десятку в секунду, и журналу они ни к чему.
                preview(self.show_gesture(link, &show)?)
            }
            GestureStep::Commit {
                gesture,
                number,
                operation,
            } => {
                let name = Name::Given(operation, fingerprint);
                let commit = Commit {
                    link,
                    gesture,
                    number,
                    name: &name,
                };
                let receipt = self.commit_sent(&commit)?;
                ServerMessage::Receipt { id, receipt }
            }
            GestureStep::Cancel { gesture } => {
                self.cancel_hand(link, gesture)?;
                ServerMessage::Done {
                    id,
                    output: Value::Null,
                }
            }
        })
    }

    fn commit_sent(&self, commit: &Commit<'_>) -> Result<Receipt, Refusal> {
        let close = |refusal| self.close_refused(commit.link, commit.name, None, refusal, None);
        match self.commit_hand(commit) {
            Ok((receipt, _)) => Ok(receipt),
            Err(Halt::Repeated(reply)) => receipt_of(*reply),
            Err(Halt::Told(refusal)) => Err(refusal),
            Err(Halt::Refused(refusal)) => Err(close(refusal)),
            Err(Halt::Failed(outcome)) => Err(close(match *outcome {
                GestureOutcome::Lost(cause) => lost(cause),
                _ => Refusal::new(RefusalCode::NotFound).because(reasons::GESTURE_OVER),
            })),
        }
    }

    fn act_on(
        &self,
        link: Link,
        action: &Action,
        fingerprint: Fingerprint,
    ) -> Result<Value, Refusal> {
        let name = Name::Given(action.operation.clone(), fingerprint);
        match self.act(link, action, &name) {
            Ok(output) => Ok(output),
            Err(Halt::Repeated(reply)) => match *reply {
                Reply::Done(output) => Ok(output),
                Reply::Refused(refusal) => Err(*refusal),
                Reply::Receipt(_) => Err(mismatch()),
            },
            Err(Halt::Told(refusal)) => Err(refusal),
            Err(Halt::Refused(refusal)) => {
                Err(self.close_refused(link, &name, None, refusal, None))
            }
            Err(Halt::Failed(_)) => Err(mismatch()),
        }
    }
}

fn receipt_of(reply: Reply) -> Result<Receipt, Refusal> {
    match reply {
        Reply::Receipt(receipt) => Ok(*receipt),
        Reply::Refused(refusal) => Err(*refusal),
        Reply::Done(_) => Err(mismatch()),
    }
}

/// Под этим ключом лежит ответ на просьбу другого вида.
fn mismatch() -> Refusal {
    Refusal::new(RefusalCode::OperationMismatch)
        .because(reasons::OPERATION_CHANGED)
        .in_field("operation")
}

/// Которое из оснований решения не разобралось.
fn in_reads(at: usize, refusal: Refusal) -> Refusal {
    let field = match refusal.field.as_deref() {
        Some(field) => format!("reads[{at}].{field}"),
        None => format!("reads[{at}]"),
    };
    refusal.in_field(field)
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
