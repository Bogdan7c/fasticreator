//! Просьбы чужого клиента: правка, отмена, жест и действие. Каждую переводят на язык общего пути, а его итог — в ответ.
use super::{
    Session,
    commits::{Commit, Trust},
    disputes::{overtaken, refusal_of},
    files::access_of_all,
    gestures::{Begin, Show},
    hands::lost,
    history::{Disputed, Seeing, Turn},
    lock::shielded,
    package::{Case, Closing, Entry, Halt, Means, Order, Since, Unready},
    state::Where,
    waiting::{Awaited, Wanted},
};
use crate::rights::Deed;
use crate::{
    clients::Link,
    operations::{BasedOn, Fingerprint, Reply},
    reasons,
};
use document::{
    editor::{Batch, CommandError, Direction, GestureOutcome, Unprepared},
    model::knowledge::Question,
};
use operations::{Account, PackageFault, Unborn, run, unit_of};
use protocol::{
    Action, Edit, EditMode, EventNumber, GestureId, GestureStep, OperationId, Receipt, Refusal,
    RefusalCode, RequestId, Revision, ServerMessage, Value, VariantId,
};
use std::{convert::Infallible, sync::Arc};

/// Отказ пакета вместе с вопросами, на которые ему не хватило ответов.
#[derive(Debug)]
pub(super) struct Faulty {
    pub fault: PackageFault,
    pub questions: Vec<Question>,
}

impl From<CommandError> for Box<Faulty> {
    fn from(cause: CommandError) -> Self {
        Self::new(Faulty {
            questions: questions_of(Some(&cause)),
            fault: cause.into(),
        })
    }
}

pub(super) fn questions_of(cause: Option<&CommandError>) -> Vec<Question> {
    match cause {
        Some(CommandError::NotReady(questions)) => questions.clone(),
        _ => Vec::new(),
    }
}

/// Исполняет присланный пакет.
pub(super) fn run_sent(
    batch: &mut Batch,
    commands: &[protocol::Command],
) -> Result<Account, Box<Faulty>> {
    run(batch, commands).map_err(|fault| {
        let questions = questions_of(batch.unanswered().as_ref());
        Box::new(Faulty { fault, questions })
    })
}

/// Дело действия: что делают и с чем. Примерка того же — то же дело.
fn deed_of(action: &Action) -> Deed {
    let mut input = action.input.clone();
    if let Some(fields) = input.as_object_mut() {
        fields.remove("mode");
    }
    Deed::new(&action.action, &input)
}

/// Дело жеста: пробы и подтверждение — одно и то же.
pub(super) fn of_hand(gesture: GestureId) -> Deed {
    Deed::new("gesture", &gesture.0)
}

/// Отмена или повтор.
pub(super) struct Step {
    pub operation: OperationId,
    pub variant: VariantId,
    pub expected: Revision,
    pub direction: Direction,
}

impl Session {
    pub(super) fn edit(
        &self,
        link: Link,
        mut edit: Edit,
        fingerprint: Fingerprint,
    ) -> Result<Receipt, Refusal> {
        let based_on = Since::Seen(BasedOn::Revision(edit.place.variant, edit.expected));
        let deed = Deed::of("edit", &(&edit.place, &edit.commands));
        let mut case = Case::sent(link, &edit.operation, fingerprint, based_on, deed);
        if edit.mode == EditMode::DryRun {
            case.is_trial = true;
            case.key = None;
        }
        let done = self.run_edit(&case, &mut edit);
        let done = self.conclude(&case, done, |unready| close_unready(&case, &edit, unready));
        done.or_else(receipt_of)
    }

    fn run_edit(
        &self,
        case: &Case,
        edit: &mut Edit,
    ) -> Result<Receipt, Halt<Unready<Box<Faulty>>>> {
        let access = access_of_all(&edit.commands);
        let variant = edit.place.variant;
        let site = self.within(|inside, now| {
            let rights = access.iter().map(|one| one.right);
            inside.look_first(case, variant, &edit.commands, rights, now)
        })?;
        let place = super::reads::address(&edit.place)?;
        let demands = self.demands_of_edit(site, access)?;
        demands.settle(&mut edit.commands);
        let edit = &*edit;
        let order = Order {
            case: case.clone(),
            variant: Where::Named(variant),
            place,
            expected: Some(edit.expected),
            mode: edit.mode,
            means: Means::Sent(demands),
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
            |stand, ready, account, variant| {
                let snapshots = (stand.current(), ready.document());
                let report = account.report(snapshots, ready.change(), variant);
                match edit.mode {
                    EditMode::Apply => report,
                    EditMode::DryRun => Unborn::in_trial(ready.document()).report(report),
                }
            },
        );
        done.map(|carried| carried.receipt)
    }

    pub(super) fn step(
        &self,
        link: Link,
        step: Step,
        fingerprint: Fingerprint,
    ) -> Result<Receipt, Refusal> {
        let based_on = Since::Seen(BasedOn::Revision(step.variant, step.expected));
        let deed = Deed::of(
            "history",
            &(step.variant.0, step.direction == Direction::Back),
        );
        let turn = Turn {
            case: Case::sent(link, &step.operation, fingerprint, based_on, deed),
            variant: Where::Named(step.variant),
            expected: Some(step.expected),
            direction: step.direction,
            seeing: Seeing::ReceiptOnly,
        };
        let done = self.conclude(&turn.case, self.turn(&turn), |disputed| {
            let Disputed {
                conflict,
                sight,
                needs,
            } = disputed;
            Closing::on(needs, refusal_of(&conflict, &sight))
        });
        done.map(|carried| carried.receipt).or_else(receipt_of)
    }

    pub(super) fn gesture(
        &self,
        link: Link,
        id: RequestId,
        step: GestureStep,
        fingerprint: Fingerprint,
    ) -> Result<ServerMessage, Refusal> {
        let preview = |preview| ServerMessage::Preview { id, preview };
        Ok(match step {
            GestureStep::Begin {
                gesture,
                expected,
                place,
            } => {
                let begin = Begin {
                    gesture,
                    expected,
                    place: &place,
                };
                preview(self.told(link, self.begin_gesture_of(link, &begin))?)
            }
            GestureStep::Show {
                gesture,
                number,
                commands,
            } => {
                let show = Show {
                    gesture,
                    number,
                    commands,
                    fingerprint,
                };
                // Отказ в пробе видит тот, кто её прислал. Их бывает по десятку в секунду, и журналу они ни к чему.
                preview(self.show_gesture(link, show)?)
            }
            GestureStep::Commit {
                gesture,
                number,
                operation,
            } => {
                let based_on = Since::Gesture(gesture);
                let commit = Commit {
                    case: Case::sent(link, &operation, fingerprint, based_on, of_hand(gesture)),
                    gesture,
                    number,
                    trust: Trust::WhatWasSeen,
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

    fn commit_sent(&self, commit: &Commit) -> Result<Receipt, Refusal> {
        let done = self.commit_hand(commit);
        let done = self.conclude(&commit.case, done, |outcome| {
            let refusal = match outcome {
                GestureOutcome::Lost(cause) => lost(cause),
                _ => Refusal::new(RefusalCode::NotFound).because(reasons::GESTURE_OVER),
            };
            Closing::on(Vec::new(), refusal)
        });
        done.map(|(receipt, _)| receipt).or_else(receipt_of)
    }

    pub(super) fn act_on(
        &self,
        link: Link,
        action: &Action,
        fingerprint: Fingerprint,
    ) -> Result<Value, Refusal> {
        let (case, seen) = self.case_of(link, action, fingerprint)?;
        let done = self.concluded(&case, self.act(&case, action, seen));
        answer_in(done).map(Arc::unwrap_or_clone)
    }

    /// Чьё это действие и что его заказчик видел последним. Второго нет у того, чему до проекта нет дела.
    pub(super) fn case_of(
        &self,
        link: Link,
        action: &Action,
        fingerprint: Fingerprint,
    ) -> Result<(Case, Option<EventNumber>), Refusal> {
        let port = &self.0.ports.actions;
        let is_about_project = shielded(|| port.is_about_project(&action.action, &action.input))?;
        let seen = action.seen.filter(|_| is_about_project);
        if is_about_project && seen.is_none() {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::MESSAGE_MALFORMED)
                .in_field("seen")
                .with("why", "this action needs the last event you have seen"));
        }
        let based_on = seen.map_or(Since::Program, |seen| Since::Seen(BasedOn::Event(seen)));
        let deed = deed_of(action);
        let case = Case::sent(link, &action.operation, fingerprint, based_on, deed);
        Ok((case, seen))
    }

    /// Общий конец действия: о неудаче рассказывают, а повтор получает прежний ответ.
    pub(super) fn concluded<T>(
        &self,
        case: &Case,
        done: Result<T, Halt<Infallible>>,
    ) -> Result<T, Reply> {
        self.conclude(case, done, |never| match never {})
    }
}

fn close_unready(case: &Case, edit: &Edit, unready: Unready<Box<Faulty>>) -> Closing {
    let Unready {
        why,
        place,
        sight,
        unborn,
        needs,
        ran: _,
    } = unready;
    let fault = |fault: PackageFault| unborn.refusal(Refusal::from(fault.of(&edit.commands)));
    match why {
        Unprepared::Refused(faulty) => {
            let Faulty {
                fault: own,
                questions,
            } = *faulty;
            let refusal = fault(own);
            let waits = refusal.code == RefusalCode::NotReady;
            let wanted = || Wanted::Sent {
                place,
                commands: edit.commands.clone(),
            };
            let awaited =
                waits.then(|| Awaited::new(case, edit.place.variant, wanted(), questions));
            Closing {
                awaited: awaited.flatten(),
                ..Closing::on(needs, refusal)
            }
        }
        Unprepared::Conflict(conflict) => Closing::on(needs, refusal_of(&conflict, &sight)),
        Unprepared::Overtaken { conflict, refusal } => {
            Closing::on(needs, overtaken(fault(refusal.fault), &conflict, &sight))
        }
    }
}

fn receipt_of(reply: Reply) -> Result<Receipt, Refusal> {
    match reply {
        Reply::Receipt(receipt) => Ok(Arc::unwrap_or_clone(receipt)),
        Reply::Refused(refusal) => Err(Arc::unwrap_or_clone(refusal)),
        Reply::Done(_) => Err(mismatch()),
    }
}

/// Чем кончилось действие. Повтору достаётся прежний ответ, и это такой же ответ, какой бы дорогой ни просили.
pub(super) fn answer_in(done: Result<Arc<Value>, Reply>) -> Result<Arc<Value>, Refusal> {
    match done {
        Ok(output) | Err(Reply::Done(output)) => Ok(output),
        Err(reply) => Err(refusal_in(reply)),
    }
}

/// Отказ, который лежит под этим ключом.
fn refusal_in(reply: Reply) -> Refusal {
    match reply {
        Reply::Refused(refusal) => Arc::unwrap_or_clone(refusal),
        Reply::Done(_) | Reply::Receipt(_) => mismatch(),
    }
}

/// Под этим ключом лежит ответ на просьбу другого вида.
pub(super) fn mismatch() -> Refusal {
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
