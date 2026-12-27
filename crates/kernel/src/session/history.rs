//! Отмена и повтор: клиент снимает и возвращает своё, не трогая чужого.
use super::{
    Session,
    disputes::Sight,
    lock::shielded,
    package::{Carried, Halt, Name, edit_right},
    state::{Inside, named, told},
};
use crate::{
    clients::Link,
    events::{Cause, News},
    operations::{Operation, Reply},
    reasons, record,
    rights::Permit,
    time::Now,
};
use document::editor::{
    Author, Conflict, Direction, HistoryStep, Operation as Named, PreparedStep, Signature,
};
use operations::{fault_of_history, touched_between};
use protocol::{
    EditMode, EventBody, OperationId, Receipt, Refusal, RefusalCode, Revision, Touched,
};

pub(super) struct Turn<'a> {
    pub link: Link,
    pub name: &'a Name,
    /// Версия, которую клиент видел. `None` — окно: оно шагает от того, что есть.
    pub expected: Option<Revision>,
    pub direction: Direction,
}

/// Шаг задел бы чужую работу.
pub(super) struct Disputed {
    pub conflict: Box<Conflict>,
    pub sight: Sight,
}

struct Begun {
    operation: OperationId,
    author: Author,
    permits: Vec<Permit>,
    step: HistoryStep,
    world: u64,
    attempts: u32,
    sight: Sight,
}

impl Inside {
    fn begin_turn(&mut self, turn: &Turn<'_>, now: Now) -> Result<Begun, Halt<Disputed>> {
        let link = turn.link;
        let author = self.author_of(link)?;
        let memo = turn.name.memo(self, turn.expected);
        self.recall(link, &edit_right(), memo.as_ref(), now)?;
        self.check_sound()?;
        let operation = match turn.name {
            Name::Given(id, _) => id.clone(),
            Name::Unnamed => self.name_an_operation()?,
        };
        let need = edit_right().for_operation(operation.clone());
        let permits = self.hub.authorize_all(link, &[need], now);
        Ok(Begun {
            permits: permits.map_err(Halt::Told)?,
            step: self.next_step(author, turn)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, now)?,
            operation,
            author,
        })
    }

    fn next_step(&self, author: Author, turn: &Turn<'_>) -> Result<HistoryStep, Refusal> {
        if let Some(expected) = turn.expected {
            // Заодно отвечает тому, кто видел версию другого проекта или ещё не бывшую.
            self.check_seen(expected)?;
            let last = self.editor.last_revision_of(author);
            if let Some(last) = last.filter(|last| *last > named(expected)) {
                return Err(Refusal::new(RefusalCode::Conflict)
                    .because(reasons::HISTORY_MOVED_ON)
                    .in_field("expected")
                    .with("revision", last.value()));
            }
        }
        let step = self.editor.history_step(author, turn.direction);
        let step = step.map_err(|error| Refusal::from(fault_of_history(error)))?;
        step.ok_or_else(|| {
            Refusal::new(RefusalCode::NotAllowedHere).because(reasons::HISTORY_ENDED)
        })
    }

    fn release_turn(
        &mut self,
        turn: &Turn<'_>,
        begun: &Begun,
        step: PreparedStep,
        touched: Vec<Touched>,
        now: Now,
    ) -> Result<Result<Carried<()>, HistoryStep>, Halt<Disputed>> {
        let link = turn.link;
        let memo = turn.name.memo(self, turn.expected);
        self.recall(link, &edit_right(), memo.as_ref(), now)?;
        self.check_sound()?;
        self.check_world(begun.world)?;
        self.hub.confirm_all(&begun.permits, now)?;
        let operation = &begun.operation;
        let undone = step.operation();
        let undone = undone.and_then(|own| OperationId::new(own.as_str()).ok());
        let signature = Signature::named(begun.author, Named::new(operation.as_str()));
        let Ok(outcome) = self.editor.release_step(step, &signature) else {
            return Ok(Err(self.next_step(begun.author, turn)?));
        };
        let revision = told(outcome.revision());
        let cause = Cause::operation(link.client(), operation.clone());
        let body = EventBody::Undone {
            variant: super::MAIN,
            revision,
            // Без имени правок в сессии не бывает: его дают и окну.
            undone: undone.unwrap_or_else(|| operation.clone()),
            touched: touched.clone(),
        };
        self.hub.publish(News::new(cause, body), now);
        record::undone(link.client(), operation, revision);
        let receipt = Receipt {
            operation: operation.clone(),
            revision,
            mode: EditMode::Apply,
            created: Vec::new(),
            touched,
            consequences: Vec::new(),
            repeated: false,
            gesture: None,
        };
        self.keep(link, memo, &receipt, now);
        Ok(Ok(Carried {
            outcome: Some(outcome),
            told: (),
            receipt,
        }))
    }

    fn keep(&mut self, link: Link, memo: Option<Operation>, receipt: &Receipt, now: Now) {
        if let Some(memo) = memo {
            let reply = Reply::Receipt(Box::new(receipt.clone()));
            self.hub.remember(link, &memo, reply, now);
        }
    }
}

impl Session {
    pub(super) fn turn(&self, turn: &Turn<'_>) -> Result<Carried<()>, Halt<Disputed>> {
        let mut begun = self.within(|inside, now| inside.begin_turn(turn, now))?;
        for _ in 0..begun.attempts {
            let step = begun.step.clone();
            let prepared = shielded(|| step.prepare())?;
            let prepared = prepared.map_err(|conflict| {
                let sight = begun.sight.clone();
                Halt::Failed(Box::new(Disputed { conflict, sight }))
            })?;
            let touched = touched_between(prepared.before(), prepared.document(), super::MAIN);
            let released = self
                .within(|inside, now| inside.release_turn(turn, &begun, prepared, touched, now))?;
            match released {
                Ok(carried) => {
                    self.tidy();
                    return Ok(carried);
                }
                Err(step) => begun.step = step,
            }
        }
        Err(Halt::Refused(
            Refusal::new(RefusalCode::Busy)
                .because(reasons::DOCUMENT_MOVES_ON)
                .with("attempts", begun.attempts),
        ))
    }
}
