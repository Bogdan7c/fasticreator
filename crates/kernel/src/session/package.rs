//! Одна правка от начала до конца. Путь у неё один, кто бы её ни прислал: чужой клиент текстом или окно своими типами.
//!
//! ```text
//! под замком   повтор? → права → откуда правят
//! снаружи      исполнить пакет на снимке, сравнить, взвесить, составить ответ и новость
//! под замком   повтор? → права ещё раз → выпустить → новость → запомнить ответ
//! ```
//!
//! Документ успел уйти вперёд — снаружи готовят заново, но не вечно ([`SessionLimits::attempts`](crate::SessionLimits)).
use super::{
    Session,
    disputes::Sight,
    lock::shielded,
    state::{Awaited, Inside, Wanted, told},
};
use crate::{
    clients::Link,
    events::{Cause, News},
    operations::{Fingerprint, Operation, Recall, Reply},
    reasons, record,
    rights::{Need, Permit, RealPath},
    time::Now,
};
use document::{
    editor::{
        Author, Batch, CommandError, CommandOutcome, EditorCommand, Operation as Named, Ready,
        Signature, Standpoint, Unprepared,
    },
    model::{
        dispute::Unit,
        knowledge::Question,
        project::{Place, Project},
    },
};
use operations::{Access, Report, Unborn, label_of, touched_between};
use protocol::{
    Change, EditMode, EventBody, Named as Created, OperationId, Receipt, Refusal, RefusalCode,
    Revision, Right, Touched,
};

/// Просьба, которую надо выполнить: кто, где, от какой версии и на каких правах.
pub(super) struct Order {
    pub link: Link,
    pub name: Name,
    pub place: Place,
    /// Версия, которую видел клиент. `None` — нынешняя: окно правит то, что показывает.
    pub expected: Option<Revision>,
    pub mode: EditMode,
    pub means: Means,
    pub entry: Entry,
    /// Как клиент сам назвал запись истории.
    pub label: Option<String>,
}

/// Как зовётся операция.
pub(super) enum Name {
    /// Имя дал клиент: повтор под ним получит прежний ответ.
    Given(OperationId, Fingerprint),
    /// Клиент её не назвал. Имя даст сессия, повторять такую нечем.
    Unnamed,
}

/// Каких прав операция требует.
pub(super) enum Means {
    /// Известны заранее: их видно по присланному тексту.
    Known(Vec<Need>),
    /// Их назовут сами команды, когда пакет исполнят.
    Commands,
}

/// Куда правка ляжет в истории.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Own,
    /// Дописать прошлую запись автора, если после этой версии документ никто не трогал.
    Completes(Revision),
}

/// Правка принята.
pub(super) struct Carried<T> {
    pub outcome: Option<CommandOutcome>,
    pub told: T,
    pub receipt: Receipt,
}

/// Дело не вышло. `F` — то, о чём подробности знает только сам документ.
pub(super) enum Halt<F> {
    /// Уже выполнена раньше.
    Repeated(Box<Reply>),
    /// Ядро уже рассказало об этом отказе: права оно проверяет само.
    Told(Refusal),
    Refused(Refusal),
    Failed(Box<F>),
}

impl<F> From<Refusal> for Halt<F> {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// Правку не подготовить, и всё, что нужно, чтобы рассказать почему.
pub(super) struct Unready<E> {
    pub why: Unprepared<E>,
    pub sight: Sight,
    pub operation: OperationId,
    /// Номера созданного, которые так и остались ничьими.
    pub unborn: Unborn,
}

/// Клиента пустили к документу.
pub(super) struct Admitted {
    pub operation: OperationId,
    pub author: Author,
    pub permits: Vec<Permit>,
    pub stand: Standpoint,
    pub world: u64,
    pub attempts: u32,
    pub sight: Sight,
    pub is_owner: bool,
}

/// То, что составлено снаружи и под замком только расходится по местам.
struct Composed {
    label: String,
    /// Для новости.
    touched: Vec<Touched>,
    /// Для клиента.
    receipt: Receipt,
    /// Для памяти о повторах.
    kept: Receipt,
}

enum Step {
    Released(Box<CommandOutcome>, Receipt),
    /// Документ ушёл вперёд: вот откуда готовить заново.
    Again(Box<Standpoint>),
}

pub(super) fn edit_right() -> Need {
    Need::new(Right::EditDirectly).in_variant(super::MAIN)
}

impl Name {
    /// Под чем ядро помнит ответ.
    pub fn memo(&self, inside: &Inside, based_on: Option<Revision>) -> Option<Operation> {
        match self {
            Self::Given(id, fingerprint) => Some(Operation {
                project: inside.world.key(),
                id: id.clone(),
                fingerprint: *fingerprint,
                based_on,
            }),
            Self::Unnamed => None,
        }
    }
}

impl Order {
    fn memo(&self, inside: &Inside) -> Option<Operation> {
        // Пробу повторяют сколько угодно, и ключ она не занимает: под ним придёт сама правка.
        let is_kept = self.mode == EditMode::Apply;
        let memo = is_kept.then(|| self.name.memo(inside, self.expected));
        memo.flatten()
    }
}

impl Inside {
    /// Не была ли эта операция уже выполнена.
    pub fn recall<F>(
        &mut self,
        link: Link,
        need: &Need,
        memo: Option<&Operation>,
        now: Now,
    ) -> Result<(), Halt<F>> {
        let Some(memo) = memo else {
            return Ok(());
        };
        match self.hub.recall(link, need, memo, now) {
            Ok(Recall::New) => Ok(()),
            Ok(Recall::Repeated(reply)) => Err(Halt::Repeated(Box::new(reply))),
            Err(refusal) if refusal.code == RefusalCode::Forbidden => Err(Halt::Told(refusal)),
            Err(refusal) => Err(Halt::Refused(refusal)),
        }
    }

    fn admit<F>(&mut self, order: &Order, now: Now) -> Result<Admitted, Halt<F>> {
        let link = order.link;
        let author = self.author_of(link)?;
        self.recall(link, &edit_right(), order.memo(self).as_ref(), now)?;
        self.check_sound()?;
        let operation = match &order.name {
            Name::Given(id, _) => id.clone(),
            Name::Unnamed => self.name_an_operation()?,
        };
        let needs = match &order.means {
            Means::Known(needs) => needs.as_slice(),
            Means::Commands => &[edit_right()],
        };
        let needs: Vec<_> = needs
            .iter()
            .map(|need| need.clone().for_operation(operation.clone()))
            .collect();
        let permits = match order.mode {
            EditMode::Apply => self.hub.authorize_all(link, &needs, now),
            EditMode::DryRun => self.hub.foresee_all(link, &needs, now).map(|()| Vec::new()),
        };
        Ok(Admitted {
            author,
            permits: permits.map_err(Halt::Told)?,
            stand: self.standpoint(author, order.expected)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, now)?,
            is_owner: self.is_owner(link),
            operation,
        })
    }

    pub fn sight_of(&mut self, link: Link, now: Now) -> Result<Sight, Refusal> {
        Ok(Sight {
            content: self.content_for(link, super::MAIN, now)?,
            people: self.people.by_author(),
            most: self.limits.conflicts_told,
        })
    }

    fn release<F>(
        &mut self,
        order: &Order,
        admitted: &Admitted,
        ready: Ready,
        composed: Composed,
        now: Now,
    ) -> Result<Step, Halt<F>> {
        let link = order.link;
        let memo = order.memo(self);
        self.recall(link, &edit_right(), memo.as_ref(), now)?;
        self.check_sound()?;
        self.check_world(admitted.world)?;
        self.hub.confirm_all(&admitted.permits, now)?;
        let operation = &admitted.operation;
        let signature = Signature::named(admitted.author, Named::new(operation.as_str()));
        let before = self.revision();
        let released = match order.entry {
            // Условие то же, что у окна: за это время не было ни чужой правки, ни своего жеста.
            Entry::Completes(since)
                if since == before && !self.hands.contains_key(&admitted.author) =>
            {
                self.editor.release_completing(ready, &signature)
            }
            Entry::Own | Entry::Completes(_) => self.editor.release(ready, &signature),
        };
        let Ok(outcome) = released else {
            let stand = self.standpoint(admitted.author, order.expected)?;
            return Ok(Step::Again(Box::new(stand)));
        };
        let revision = told(outcome.revision());
        let Composed {
            label,
            touched,
            receipt,
            kept,
        } = composed;
        let at = |receipt| Receipt {
            revision,
            ..receipt
        };
        // Пустая правка документа не меняет: рассказывать другим не о чем.
        if revision != before {
            let cause = Cause::operation(link.client(), operation.clone());
            let body = EventBody::Edited {
                variant: super::MAIN,
                revision,
                label,
                touched,
            };
            self.hub.publish(News::new(cause, body), now);
            record::applied(link.client(), operation, revision);
        }
        if let Some(memo) = memo {
            let reply = Reply::Receipt(Box::new(at(kept)));
            self.hub.remember(link, &memo, reply, now);
        }
        self.awaited
            .retain(|one| one.client != link.client() || one.operation != *operation);
        Ok(Step::Released(Box::new(outcome), at(receipt)))
    }

    /// Запоминает отказ и рассказывает о нём.
    pub fn refuse(
        &mut self,
        link: Link,
        operation: &OperationId,
        memo: Option<&Operation>,
        refusal: &Refusal,
        now: Now,
    ) {
        let cause = Cause::operation(link.client(), operation.clone());
        self.hub.publish_refusal(cause, refusal, now);
        if let Some(memo) = memo {
            let reply = Reply::Refused(Box::new(refusal.clone()));
            self.hub.remember(link, memo, reply, now);
        }
    }

    /// Просьба ждёт ответов служб: когда они придут, клиент об этом услышит.
    pub fn await_answers(&mut self, link: Link, awaited: Awaited) {
        let client = link.client();
        self.awaited
            .retain(|one| one.client != client || one.operation != awaited.operation);
        let own = self.awaited.iter().filter(|one| one.client == client);
        if own.count() >= self.limits.awaited_per_client {
            // Свою самую давнюю просьбу клиент, скорее всего, уже бросил.
            if let Some(oldest) = self.awaited.iter().position(|one| one.client == client) {
                self.awaited.remove(oldest);
            }
        }
        self.awaited.push(awaited);
    }
}

/// Команды, которые пакет исполнил, вместе с тем, что рассказал о нём клиент.
type Kept<T> = (T, Vec<EditorCommand>);

impl Session {
    /// Выполняет пакет: `commands` собирает его поверх документа и рассказывает о нём, `report` переводит рассказ на язык
    /// клиента, когда известно, что вышло.
    pub(super) fn carry_out<T, E: From<CommandError>>(
        &self,
        order: &Order,
        reads: impl FnOnce(&Standpoint) -> Result<Vec<Unit>, Refusal>,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
        report: impl Fn(&Standpoint, &Ready, &T) -> Report,
    ) -> Result<Carried<T>, Halt<Unready<E>>> {
        let mut admitted = self.within(|inside, now| inside.admit(order, now))?;
        let reads = reads(&admitted.stand)?;
        // Окно видит, на что соглашается, и ему хватает прошлого ответа службы. Остальным нужен окончательный.
        let is_shown = admitted.is_owner && matches!(order.means, Means::Commands);
        let ground = |stand: Standpoint| if is_shown { stand.as_shown() } else { stand };
        admitted.stand = ground(admitted.stand);
        let keeping = |batch: &mut Batch| -> Result<Kept<T>, E> {
            batch.keep_commands();
            let told = commands(batch)?;
            Ok((told, batch.take_commands()))
        };
        for _ in 0..admitted.attempts {
            let prepared = shielded(|| admitted.stand.prepare(order.place, &reads, keeping))?;
            let (ready, (told, kept)) = prepared.map_err(|why| {
                Halt::Failed(Box::new(Unready {
                    why,
                    sight: admitted.sight.clone(),
                    operation: admitted.operation.clone(),
                    unborn: Unborn::beyond(admitted.stand.current()),
                }))
            })?;
            let report = report(&admitted.stand, &ready, &told);
            let receipt = receipt(&admitted, order.mode, report);
            if order.mode == EditMode::DryRun {
                return Ok(Carried {
                    outcome: None,
                    told,
                    receipt,
                });
            }
            self.check_commands(order, &mut admitted, &kept)?;
            let composed = Composed {
                label: order.label.clone().unwrap_or_else(|| label_of(&kept)),
                touched: receipt.touched.clone(),
                kept: receipt.clone(),
                receipt,
            };
            let step =
                self.within(|inside, now| inside.release(order, &admitted, ready, composed, now))?;
            match step {
                Step::Released(outcome, receipt) => {
                    self.tidy();
                    return Ok(Carried {
                        outcome: Some(*outcome),
                        told,
                        receipt,
                    });
                }
                Step::Again(stand) => admitted.stand = ground(*stand),
            }
        }
        Err(Halt::Refused(
            Refusal::new(RefusalCode::Busy)
                .because(reasons::DOCUMENT_MOVES_ON)
                .with("attempts", admitted.attempts),
        ))
    }

    /// Права, которых требуют сами команды: файл с диска, чужой шейдер. У владельца есть все.
    fn check_commands<F>(
        &self,
        order: &Order,
        admitted: &mut Admitted,
        commands: &[EditorCommand],
    ) -> Result<(), Halt<F>> {
        if admitted.is_owner || !matches!(order.means, Means::Commands) {
            return Ok(());
        }
        let needs = self.needs_of_commands(&operations::record(commands))?;
        let more: Vec<_> = needs
            .into_iter()
            .filter(|need| *need != edit_right())
            .map(|need| need.for_operation(admitted.operation.clone()))
            .collect();
        if more.is_empty() {
            return Ok(());
        }
        let permits = self.within(|inside, now| inside.hub.authorize_all(order.link, &more, now));
        admitted.permits.extend(permits.map_err(Halt::Told)?);
        Ok(())
    }

    /// Права пакета. Пути раскрывают здесь, вне замка: это поход на диск.
    pub(super) fn needs_of_commands(
        &self,
        commands: &[protocol::Command],
    ) -> Result<Vec<Need>, Refusal> {
        let access = commands
            .iter()
            .flat_map(|command| operations::access_of(&command.op, &command.input));
        let mut needs = vec![edit_right()];
        for access in access {
            // Какой вариант правят, решает место правки, а не команда.
            if access.right != Right::EditOwnVariant {
                needs.push(self.need_of(access)?);
            }
        }
        needs.dedup();
        Ok(needs)
    }

    pub(super) fn need_of(&self, access: Access) -> Result<Need, Refusal> {
        let need = Need::new(access.right);
        let Some(path) = access.path else {
            return Ok(match access.right {
                Right::ReadFiles | Right::WriteFiles => need,
                _ => need.in_variant(super::MAIN),
            });
        };
        let files = &self.0.ports.files;
        let real = shielded(|| RealPath::find(files.as_ref(), path.as_ref()))?;
        Ok(need.at(real.map_err(|problem| problem.refusal())?))
    }

    /// Общий конец всякой неудачи: рассказать о ней и запомнить, если повтор обязан получить то же.
    pub(super) fn close_refused(
        &self,
        link: Link,
        name: &Name,
        based_on: Option<Revision>,
        refusal: Refusal,
        awaited: Option<Awaited>,
    ) -> Refusal {
        self.within(|inside, now| {
            let memo = name.memo(inside, based_on);
            let cause = memo.as_ref().map(|memo| memo.id.clone());
            let cause = cause.map_or_else(|| inside.name_an_operation(), Ok);
            if let Ok(operation) = cause {
                inside.refuse(link, &operation, memo.as_ref(), &refusal, now);
            }
            if let Some(awaited) = awaited {
                inside.await_answers(link, awaited);
            }
        });
        refusal
    }
}

fn receipt(admitted: &Admitted, mode: EditMode, report: Report) -> Receipt {
    let Report {
        created,
        touched,
        consequences,
    } = report;
    Receipt {
        operation: admitted.operation.clone(),
        revision: told(admitted.stand.revision()),
        mode,
        created,
        touched,
        consequences,
        repeated: false,
        gesture: None,
    }
}

/// Рассказ о правке, команд которой в тексте не было: что стало другим, видно по самим снимкам.
pub(super) fn report_by_snapshots(before: &Project, after: &Project) -> Report {
    let touched = touched_between(before, after, super::MAIN);
    let created = touched.iter();
    let created = created.filter(|one| one.change == Change::Created);
    Report {
        created: created
            .map(|one| Created {
                name: None,
                object: one.object.clone(),
            })
            .collect(),
        touched,
        consequences: Vec::new(),
    }
}

/// Просьба клиента, которой не хватило ответов.
pub(super) fn awaiting(
    link: Link,
    operation: &OperationId,
    wanted: Wanted,
    questions: Vec<Question>,
) -> Option<Awaited> {
    (!questions.is_empty()).then(|| Awaited {
        client: link.client(),
        operation: operation.clone(),
        wanted,
        questions,
    })
}
