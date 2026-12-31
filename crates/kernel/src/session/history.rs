//! Отмена и повтор: клиент снимает и возвращает своё, не трогая чужого.
use super::{
    Session,
    bases::{Shift, Shifted},
    disputes::Sight,
    lock::shielded,
    package::{Carried, Case, Composed, Halt, moves_on},
    state::{Inside, Where, named, told},
};
use crate::{
    reasons, record,
    rights::{Need, Permit},
    time::Now,
};
use document::editor::{Author, CommandOutcome, Conflict, Direction, HistoryStep, PreparedStep};
use operations::{fault_of_history, touched_between};
use protocol::{
    EditMode, EventBody, OperationId, Receipt, Refusal, RefusalCode, Revision, VariantId,
};

pub(super) struct Turn {
    pub case: Case,
    pub variant: Where,
    /// Версия, которую клиент видел. `None` — окно: оно шагает от того, что есть.
    pub expected: Option<Revision>,
    pub direction: Direction,
    pub seeing: Seeing,
}

/// Сколько об итоге узнает тот, кто просил: столько у него и спросят прав.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seeing {
    /// Одну квитанцию.
    ReceiptOnly,
    /// Документ целиком: так работает код внутри программы.
    WholeDocument,
}

/// Шаг задел бы чужую работу.
pub(super) struct Disputed {
    pub conflict: Box<Conflict>,
    pub sight: Sight,
    pub needs: Vec<Need>,
}

struct Begun {
    variant: VariantId,
    author: Author,
    permits: Vec<Permit>,
    world: u64,
    attempts: u32,
    sight: Sight,
}

/// Шаг, который предстоит сделать, и начала веток, которые он сдвинет: он мог принести или унести принятую работу.
struct Next {
    step: HistoryStep,
    shifts: Vec<Shift>,
}

/// Шаг, готовый выйти.
struct Release {
    step: PreparedStep,
    /// Версия, которой обращаемая правка вышла в последний раз.
    published: Revision,
    shifted: Vec<Shifted>,
    composed: Composed,
}

impl Inside {
    fn begin_turn(&mut self, turn: &Turn, now: Now) -> Result<(Begun, Next), Halt<Disputed>> {
        let link = turn.case.link;
        self.recall(&turn.case, now)?;
        self.check_here(link)?;
        let variant = self.variant_at(link, turn.variant)?;
        let site = self.site(link, variant, now)?;
        let needs = match turn.seeing {
            Seeing::ReceiptOnly => vec![site.editing()],
            Seeing::WholeDocument => site.own_code(),
        };
        let rights: Vec<_> = needs.iter().map(|need| need.right).collect();
        let operation = Some(&turn.case.operation);
        self.check_rights_at_all((link, site), operation, rights, now)?;
        let author = self.author_of(link)?;
        self.check_sound()?;
        self.branch(variant)?;
        let needs = needs.into_iter();
        let needs = needs.map(|need| need.for_operation(turn.case.operation.clone()));
        let needs: Vec<_> = needs.collect();
        let permits = self.hub.authorize_all(link, &needs, now);
        let begun = Begun {
            variant,
            permits: permits.map_err(Halt::Told)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, variant, now)?,
            author,
        };
        let next = self.next_step(&begun, turn)?;
        Ok((begun, next))
    }

    fn next_step(&self, begun: &Begun, turn: &Turn) -> Result<Next, Refusal> {
        let Begun {
            variant, author, ..
        } = *begun;
        let editor = &self.branch(variant)?.editor;
        if let Some(expected) = turn.expected {
            // Заодно отвечает тому, кто видел версию другого проекта или ещё не бывшую.
            self.check_seen(variant, expected)
                .map_err(|refusal| refusal.in_field("expected"))?;
            let last = editor.last_revision_of(author);
            if let Some(last) = last.filter(|last| *last > named(expected)) {
                return Err(Refusal::new(RefusalCode::Conflict)
                    .because(reasons::HISTORY_MOVED_ON)
                    .in_field("expected")
                    .with("revision", last.value()));
            }
        }
        let step = editor.history_step(author, turn.direction);
        let step = step.map_err(|error| Refusal::from(fault_of_history(error)))?;
        let step = step.ok_or_else(|| {
            Refusal::new(RefusalCode::NotAllowedHere).because(reasons::HISTORY_ENDED)
        })?;
        let published = told(step.published());
        Ok(Next {
            shifts: self.branches.shifts_of(variant, &[published]),
            step,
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
    ) -> Result<Result<(CommandOutcome, Receipt), Next>, Halt<Disputed>> {
        let checked = self.may_step(turn, begun, now);
        let release = self.keep_if(checked, release)?;
        if !self.branches.stand_as_counted(&release.shifted) {
            // Из ветки тем временем приняли ещё что-то: её начало считают заново.
            self.spent.leave(release);
            return Ok(Err(self.next_step(begun, turn)?));
        }
        let Release {
            step,
            published,
            shifted,
            composed,
        } = release;
        let case = &turn.case;
        let undone = step.operation();
        let undone = undone.and_then(|own| OperationId::new(own.as_str()).ok());
        let signature = case.signature(begun.author, now);
        let variant = begun.variant;
        let Ok(outcome) = self.editor(variant)?.release_step(step, &signature) else {
            self.spent.leave((composed, shifted));
            return Ok(Err(self.next_step(begun, turn)?));
        };
        let revision = told(outcome.revision());
        // Без имени правок в сессии не бывает: его дают и окну.
        let undone = undone.unwrap_or_else(|| case.operation.clone());
        let body = move |touched| EventBody::Undone {
            variant,
            revision,
            undone,
            touched,
        };
        record::undone(case.link.client(), &case.operation, (variant, revision));
        let receipt = self.announce(case, (variant, revision), composed, Some(body), now);
        if let Some(branch) = self.branches.get_mut(variant) {
            branch.renumber(published, revision);
        }
        self.follow_the_bases((variant, revision), &[published], shifted, now);
        Ok(Ok((outcome, receipt)))
    }
}

impl Session {
    pub(super) fn turn(&self, turn: &Turn) -> Result<Carried<()>, Halt<Disputed>> {
        let (begun, mut next) = self.within(|inside, now| inside.begin_turn(turn, now))?;
        for _ in 0..begun.attempts {
            let Next { step, shifts } = next;
            let (published, over) = (told(step.published()), told(step.revision()));
            let prepared = shielded(|| {
                let knowledge = step.knowledge().clone();
                let count = |shift: Shift| shift.count(&knowledge);
                let step = step.prepare()?;
                Ok((step, shifts.into_iter().map(count).collect()))
            })?;
            let (step, shifted) = prepared.map_err(|conflict| {
                Halt::Failed(Box::new(Disputed {
                    conflict,
                    sight: begun.sight.clone(),
                    needs: begun.permits.iter().flat_map(Permit::needs).collect(),
                }))
            })?;
            let receipt = Receipt {
                operation: turn.case.operation.clone(),
                // Настоящую назовёт выпуск.
                revision: over,
                mode: EditMode::Apply,
                created: Vec::new(),
                touched: touched_between(step.before(), step.document(), begun.variant),
                consequences: Vec::new(),
                repeated: false,
                gesture: None,
            };
            let release = Release {
                step,
                published,
                shifted,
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
                Err(later) => next = later,
            }
        }
        Err(moves_on(begun.attempts).into())
    }
}
