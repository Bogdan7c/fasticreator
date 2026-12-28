//! Отмена и повтор: клиент снимает и возвращает своё, не трогая чужого.
use super::{
    Session,
    disputes::Sight,
    lock::shielded,
    package::{Carried, Case, Composed, Halt, moves_on},
    state::{Inside, named, told},
};
use crate::{
    reasons, record,
    rights::{Need, Permit},
    time::Now,
};
use document::editor::{
    Author, CommandOutcome, Conflict, Direction, HistoryStep, Operation as Named, PreparedStep,
    Signature,
};
use operations::{fault_of_history, touched_between};
use protocol::{
    EditMode, EventBody, OperationId, Receipt, Refusal, RefusalCode, Revision, VariantId,
};

pub(super) struct Turn {
    pub case: Case,
    pub variant: VariantId,
    /// Версия, которую клиент видел. `None` — окно: оно шагает от того, что есть.
    pub expected: Option<Revision>,
    pub direction: Direction,
    pub needs: Vec<Need>,
}

/// Шаг задел бы чужую работу.
pub(super) struct Disputed {
    pub conflict: Box<Conflict>,
    pub sight: Sight,
    pub needs: Vec<Need>,
}

struct Begun {
    author: Author,
    permits: Vec<Permit>,
    step: HistoryStep,
    world: u64,
    attempts: u32,
    sight: Sight,
}

/// Шаг, готовый выйти.
struct Release {
    step: PreparedStep,
    composed: Composed,
}

impl Inside {
    fn begin_turn(&mut self, turn: &Turn, now: Now) -> Result<Begun, Halt<Disputed>> {
        let link = turn.case.link;
        self.recall(&turn.case, now)?;
        self.check_here(link)?;
        super::check_variant(turn.variant)?;
        let author = self.author_of(link)?;
        self.check_sound()?;
        let needs = turn.needs.iter();
        let needs = needs.map(|need| need.clone().for_operation(turn.case.operation.clone()));
        let needs: Vec<_> = needs.collect();
        let permits = self.hub.authorize_all(link, &needs, now);
        Ok(Begun {
            permits: permits.map_err(Halt::Told)?,
            step: self.next_step(author, turn)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, now)?,
            author,
        })
    }

    fn next_step(&self, author: Author, turn: &Turn) -> Result<HistoryStep, Refusal> {
        if let Some(expected) = turn.expected {
            // Заодно отвечает тому, кто видел версию другого проекта или ещё не бывшую.
            self.check_seen(expected)
                .map_err(|refusal| refusal.in_field("expected"))?;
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

    fn may_step(&mut self, turn: &Turn, begun: &Begun, now: Now) -> Result<(), Halt<Disputed>> {
        self.recall(&turn.case, now)?;
        self.check_taken(turn.case.link)?;
        self.check_world(begun.world)?;
        self.hub.confirm_all(&begun.permits, now)?;
        Ok(())
    }

    fn release_turn(
        &mut self,
        turn: &Turn,
        begun: &Begun,
        release: Release,
        now: Now,
    ) -> Result<Result<(CommandOutcome, Receipt), HistoryStep>, Halt<Disputed>> {
        let checked = self.may_step(turn, begun, now);
        let Release { step, composed } = self.keep_if(checked, release)?;
        let case = &turn.case;
        let undone = step.operation();
        let undone = undone.and_then(|own| OperationId::new(own.as_str()).ok());
        let signature = Signature::named(begun.author, Named::new(case.operation.as_str()));
        let Ok(outcome) = self.editor.release_step(step, &signature) else {
            self.spent.leave(composed);
            return Ok(Err(self.next_step(begun.author, turn)?));
        };
        let revision = told(outcome.revision());
        // Без имени правок в сессии не бывает: его дают и окну.
        let undone = undone.unwrap_or_else(|| case.operation.clone());
        let body = move |touched| EventBody::Undone {
            variant: super::MAIN,
            revision,
            undone,
            touched,
        };
        record::undone(case.link.client(), &case.operation, revision);
        let receipt = self.announce(case, revision, composed, Some(body), now);
        Ok(Ok((outcome, receipt)))
    }
}

impl Session {
    pub(super) fn turn(&self, turn: &Turn) -> Result<Carried<()>, Halt<Disputed>> {
        let mut begun = self.within(|inside, now| inside.begin_turn(turn, now))?;
        for _ in 0..begun.attempts {
            let step = begun.step.clone();
            let prepared = shielded(|| step.prepare())?;
            let step = prepared.map_err(|conflict| {
                Halt::Failed(Box::new(Disputed {
                    conflict,
                    sight: begun.sight.clone(),
                    needs: begun.permits.iter().flat_map(Permit::needs).collect(),
                }))
            })?;
            let receipt = Receipt {
                operation: turn.case.operation.clone(),
                // Настоящую назовёт выпуск.
                revision: told(begun.step.revision()),
                mode: EditMode::Apply,
                created: Vec::new(),
                touched: touched_between(step.before(), step.document(), super::MAIN),
                consequences: Vec::new(),
                repeated: false,
                gesture: None,
            };
            let release = Release {
                step,
                composed: Composed::of(receipt, &begun.permits),
            };
            let released =
                self.within(|inside, now| inside.release_turn(turn, &begun, release, now))?;
            match released {
                Ok((outcome, receipt)) => {
                    self.tidy();
                    return Ok(Carried {
                        outcome: Some(outcome),
                        told: (),
                        receipt,
                    });
                }
                Err(step) => begun.step = step,
            }
        }
        Err(moves_on(begun.attempts).into())
    }
}
