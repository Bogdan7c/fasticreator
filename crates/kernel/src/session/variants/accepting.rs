//! Работа из одной ветки входит в другую — вся или выбранная часть.
//!
//! ```text
//! под замком   повтор? → права на обе ветки → снимки, начало, откуда правят
//! снаружи      выбрать часть вместе с тем, без чего она не живёт, свести, составить ответ
//! под замком   повтор? → права ещё раз → то ли начало → выпустить → сдвинуть начало → новость → память
//! ```
//!
//! В ветке, куда принимают, это одна обычная запись истории того, кто принял: её отменяют и повторяют, как всякую другую.
use super::{Halted, Session};
use crate::{
    detail::Shown,
    operations::Kept,
    reasons, record,
    rights::{Need, Permit},
    session::{
        bases::{Moved, Passed, TakenBase},
        branches::no_such,
        disputes::{Sight, refusal_of},
        lock::shielded,
        package::{Case, Closing, Composed, Halt, moves_on, report_by_snapshots},
        state::{Inside, told},
    },
    time::Now,
};
use document::{
    editor::{Acceptance, Author, NotAccepted, Ready, Standpoint, Work},
    model::project::{CannotChoose, Choice, Pick, Project, Pulled as Tied, Verdict},
};
use operations::{PackageFault, object_name, object_of, unit_name, unit_of};
use protocol::{
    AcceptWork, AcceptedWork, EditMode, EventBody, Pulled, Receipt, Refusal, RefusalCode, Revision,
    Right, Value, VariantChange, VariantId,
};
use std::sync::Arc;

/// Всё, что взяли под замком.
struct Begun {
    author: Author,
    permits: Vec<Permit>,
    from: VariantId,
    into: VariantId,
    /// Которая из двух выросла из другой: начало лежит у неё.
    child: VariantId,
    world: u64,
    attempts: u32,
    sight: Sight,
    /// Ветка `into`, на которую смотрели, решая споры. Она одна на все попытки: о том, что вышло позже, никто ещё не решал.
    seen: Option<Project>,
}

/// Снимки, по которым работу готовят. Не легла — берут новые.
struct Ground {
    head: Project,
    /// Версия, из которой берут.
    at: Revision,
    base: TakenBase,
    stand: Standpoint,
}

/// Работа, готовая выйти.
struct Release {
    ready: Ready,
    base: Moved,
    composed: Composed,
}

/// Почему работу не приняли.
struct Declined {
    why: Box<NotAccepted>,
    sight: Sight,
    needs: Vec<Need>,
}

impl Inside {
    fn begin_acceptance(
        &mut self,
        case: &Case,
        work: &AcceptWork,
        now: Now,
    ) -> Result<(Begun, Ground), Halted> {
        let link = case.link;
        self.begin_deed(case, now)?;
        let from = work.from;
        let read = |variant| Need::new(Right::ReadProject).in_variant(variant);
        let foresee = |inside: &mut Self, need: Need| {
            let needs = [need.for_operation(case.operation.clone())];
            let foreseen = inside.hub.foresee_all(link, &needs, now);
            foreseen.map_err(Halted::Told)
        };
        foresee(self, read(from))?;
        self.branch(from)
            .map_err(|refusal| refusal.in_field("from"))?;
        let parent = self.branches.grown(from).map(|grown| grown.parent);
        let into = work.into.or(parent).ok_or_else(not_related)?;
        if from == into {
            let same = Refusal::new(RefusalCode::Malformed).because(reasons::VARIANT_SAME);
            return Err(same.in_field("into").into());
        }
        // Взять в свою ветку свежее оттуда, откуда она выросла, — та же правка своей ветки. Во всех остальных случаях это
        // решение о чьей-то работе, пусть даже ветка, куда её берут, своя.
        let is_fresh = self.branches.grown(into).map(|grown| grown.parent) == Some(from);
        let merge = if is_fresh && self.is_own(link, into) && !self.is_owner(link) {
            self.site(link, into, now)?.editing()
        } else {
            Need::new(Right::Merge).in_variant(into)
        };
        foresee(self, merge.clone())?;
        self.branch(into)
            .map_err(|refusal| refusal.in_field("into"))?;
        let (here, there) = (
            self.detail_for(link, into, now)?,
            self.detail_for(link, from, now)?,
        );
        let mut needs = vec![merge, read(from)];
        needs.extend(self.reading_to_carry(link, (from, into), now)?);
        let needs = needs.into_iter();
        let needs: Vec<_> = needs
            .map(|need| need.for_operation(case.operation.clone()))
            .collect();
        if !work.prevails.is_empty() && !self.is_owner(link) && !self.is_own(link, into) {
            // Право принимать — ещё не право решать за человека, чья работа лучше.
            return Err(Refusal::new(RefusalCode::Forbidden)
                .because(reasons::VARIANT_NOT_YOUR_DISPUTE)
                .in_field("prevails")
                .into());
        }
        let child = if parent == Some(into) {
            from
        } else if is_fresh {
            into
        } else {
            return Err(not_related().into());
        };
        // Версии сверяют раньше, чем тратят согласие «один раз».
        let seen = self.seen_deciding(work, into)?;
        let author = self.author_of(link)?;
        let ground = self.ground_of(author, (from, into, child), work.at)?;
        let permits = match work.mode {
            EditMode::Apply => self.hub.authorize_all(link, &needs, now),
            EditMode::DryRun => self.hub.foresee_all(link, &needs, now).map(|()| Vec::new()),
        };
        let sight = Sight {
            shown: Shown::of(here.min(there), [from, into]),
            ..self.sight_of(link, into, now)?
        };
        let begun = Begun {
            author,
            permits: permits.map_err(Halted::Told)?,
            from,
            into,
            child,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight,
            seen,
        };
        Ok((begun, ground))
    }

    /// Какой была ветка `into`, когда о спорах решали. `None` — ничего и не решали.
    fn seen_deciding(
        &self,
        work: &AcceptWork,
        into: VariantId,
    ) -> Result<Option<Project>, Refusal> {
        if work.prevails.is_empty() {
            return Ok(None);
        }
        let unnamed = |field| {
            Refusal::new(RefusalCode::Malformed)
                .because(reasons::VARIANT_DECIDED_UNSEEN)
                .in_field(field)
        };
        work.at.ok_or_else(|| unnamed("at"))?;
        let seen_at = work.into_at.ok_or_else(|| unnamed("into_at"))?;
        let seen = self.document_at(into, seen_at);
        seen.map(Some)
            .map_err(|refusal| refusal.in_field("into_at"))
    }

    fn ground_of(
        &self,
        author: Author,
        (from, into, child): (VariantId, VariantId, VariantId),
        at: Option<Revision>,
    ) -> Result<Ground, Refusal> {
        let at = match at {
            Some(at) => at,
            None => self.revision(from)?,
        };
        let head = self.document_at(from, at)?;
        let grown = self.branches.grown(child).ok_or_else(not_related)?;
        grown.base.check_not_before(at, from == child)?;
        Ok(Ground {
            head,
            at,
            base: grown.base.taken(),
            stand: self.standpoint(author, into, None)?,
        })
    }

    fn may_accept(&mut self, case: &Case, begun: &Begun, now: Now) -> Result<(), Halt<Declined>> {
        self.recall(case, now)?;
        self.check_taken(case.link)?;
        self.check_world(begun.world)?;
        self.hub.confirm_all(&begun.permits, now)?;
        self.branch(begun.from)?;
        self.branch(begun.into)?;
        Ok(())
    }

    /// `Err` внутри — ветки успели уйти вперёд: вот откуда готовить заново.
    fn release_acceptance(
        &mut self,
        (case, work): (&Case, &AcceptWork),
        begun: &Begun,
        (number, at): (u64, Revision),
        release: Release,
        now: Now,
    ) -> Result<Result<Receipt, Ground>, Halt<Declined>> {
        let checked = self.may_accept(case, begun, now);
        let release = self.keep_if(checked, release)?;
        let &Begun {
            author,
            from,
            into,
            child,
            ..
        } = begun;
        let grown = self.branches.grown(child);
        if grown.is_none_or(|grown| grown.base.number != number) {
            self.spent.leave(release);
            return Ok(Err(self.ground_of(author, (from, into, child), work.at)?));
        }
        let Release {
            ready,
            base,
            composed,
        } = release;
        let label = label_of(work);
        let signature = case.signature(author, now).labelled(&label);
        let Ok(outcome) = self.editor(into)?.release(ready, &signature) else {
            self.spent.leave((base, composed));
            return Ok(Err(self.ground_of(author, (from, into, child), work.at)?));
        };
        let revision = told(outcome.revision());
        let body = move |touched| EventBody::Edited {
            variant: into,
            revision,
            label,
            touched,
            from_variant: Some(from),
        };
        record::applied(case.link.client(), &case.operation, (into, revision));
        let receipt = self.announce(case, (into, revision), composed, Some(body), now);
        if let Some(branch) = self.branches.get_mut(into) {
            branch.note_accepted(revision, from);
        }
        let passed = Passed {
            from,
            at,
            into,
            released: revision,
        };
        self.move_base(child, base, passed);
        self.tell_variant(case.cause(), child, VariantChange::Accepted, now);
        self.spent.leave(outcome);
        Ok(Ok(receipt))
    }
}

fn not_related() -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere)
        .because(reasons::VARIANT_NOT_RELATED)
        .in_field("into")
}

fn label_of(work: &AcceptWork) -> String {
    work.label
        .clone()
        .unwrap_or_else(|| super::ACCEPT.to_owned())
}

fn choice_of(
    choice: &protocol::Choice,
    begun: &Begun,
    documents: [&Project; 2],
) -> Result<Choice, Refusal> {
    let picks = |list| picks_of(("choice", list), begun, documents);
    Ok(match choice {
        protocol::Choice::Everything => Choice::Everything,
        protocol::Choice::Only(list) => Choice::Only(picks(list)?),
        protocol::Choice::Except(list) => Choice::Except(picks(list)?),
    })
}

/// Названное клиентом — частями документа. Объект ищут там, где он есть: созданного нет в начале, убранного — в самой ветке.
fn picks_of(
    (field, list): (&str, &[protocol::Pick]),
    begun: &Begun,
    documents: [&Project; 2],
) -> Result<Vec<Pick>, Refusal> {
    let pick = |(at, pick): (usize, &protocol::Pick)| -> Result<Pick, Refusal> {
        let field = || format!("{field}[{at}]");
        let named = match pick {
            protocol::Pick::Object(object) => object_of(object).map(Pick::Object),
            protocol::Pick::Part(unit) => {
                let variant = unit.place.variant;
                if ![begun.from, begun.into].contains(&variant) {
                    return Err(no_such(variant).in_field(field()));
                }
                let [first, second] = documents.map(|document| unit_of(unit, document));
                first.or(second).map(Pick::Part)
            }
        };
        named.map_err(|fault| Refusal::from(fault).in_field(field()))
    };
    list.iter().enumerate().map(pick).collect()
}

impl Declined {
    fn closing(self) -> Closing {
        let Self { why, sight, needs } = self;
        let refusal = match *why {
            NotAccepted::Conflict(conflict) => {
                return Closing::on(needs, refusal_of(&conflict, &sight));
            }
            NotAccepted::Refused(cause) => Refusal::from(PackageFault::from(cause)),
            NotAccepted::Cannot(why) => cannot(why, sight.variant),
        };
        Closing::on(needs, refusal)
    }
}

/// Почему названного отдельно не взять.
fn cannot(why: CannotChoose, variant: VariantId) -> Refusal {
    match why {
        CannotChoose::Nothing => {
            Refusal::new(RefusalCode::NotAllowedHere).because(reasons::VARIANT_NOTHING_TO_ACCEPT)
        }
        CannotChoose::NotThere(pick) => {
            let refusal = Refusal::new(RefusalCode::NotFound)
                .because(reasons::VARIANT_PICK_NOT_CHANGED)
                .in_field("choice");
            match *pick {
                Pick::Object(object) => refusal.about(object_name(object)),
                Pick::Part(unit) => {
                    let unit = unit_name(unit, variant);
                    let part = unit.part.clone().unwrap_or_default();
                    refusal.about(unit.object).with("part", part)
                }
            }
        }
        CannotChoose::Breaks { rule, objects, .. } => {
            let objects = objects.into_iter().map(object_name);
            let objects: Vec<Value> = objects.map(|own| super::printed(&own)).collect();
            Refusal::new(RefusalCode::NotAllowedHere)
                .because(reasons::VARIANT_CANNOT_PART)
                .in_field("choice")
                .with("rule", rule.code())
                .with("because_of", objects)
        }
    }
}

impl Session {
    pub(super) fn accept(&self, case: &Case, work: &AcceptWork) -> Result<AcceptedWork, Halted> {
        let case = &case.in_mode(work.mode);
        let done = self.accept_work_of(case, work);
        done.map_err(|halt| halt.settled(|declined| self.close(case, declined.closing())))
    }

    fn accept_work_of(
        &self,
        case: &Case,
        work: &AcceptWork,
    ) -> Result<AcceptedWork, Halt<Declined>> {
        let begun = self.within(|inside, now| inside.begin_acceptance(case, work, now));
        let (begun, mut ground) = begun.map_err(Halt::widened)?;
        for _ in 0..begun.attempts {
            let Ground {
                head,
                at,
                base,
                stand,
            } = ground;
            let (choice, verdict) = shielded(|| {
                let documents = [&head, &base.document];
                let choice = choice_of(&work.choice, &begun, documents)?;
                let prevails = picks_of(("prevails", &work.prevails), &begun, documents)?;
                let seen = begun.seen.clone();
                let verdict = seen.map(|seen| Verdict { prevails, seen });
                Ok::<_, Refusal>((choice, verdict))
            })??;
            let number = base.number;
            let task = Work {
                base: base.document,
                head,
                choice,
                verdict,
            };
            let (accepted, release) = shielded(|| {
                let acceptance = stand.accept(&task).map_err(|why| {
                    Halt::Failed(Box::new(Declined {
                        why: Box::new(why),
                        sight: begun.sight.clone(),
                        needs: begun.permits.iter().flat_map(Permit::needs).collect(),
                    }))
                })?;
                let grounds = (&stand, &task.base);
                Ok::<_, Halt<Declined>>(prepared(case, work, &begun, at, (grounds, acceptance)))
            })??;
            if work.mode == EditMode::DryRun {
                return Ok(accepted);
            }
            let step = self.within(|inside, now| {
                inside.release_acceptance((case, work), &begun, (number, at), release, now)
            })?;
            match step {
                Ok(receipt) => {
                    self.tidy();
                    return Ok(AcceptedWork {
                        receipt,
                        ..accepted
                    });
                }
                Err(next) => ground = next,
            }
        }
        Err(moves_on(begun.attempts).into())
    }
}

/// Составляет ответ и то, что запомнят: версию в них поставит выпуск.
fn prepared(
    case: &Case,
    work: &AcceptWork,
    begun: &Begun,
    at: Revision,
    ((stand, former), acceptance): ((&Standpoint, &Project), Acceptance),
) -> (AcceptedWork, Release) {
    let Acceptance {
        ready,
        base,
        taken,
        pulled,
        left,
        overruled,
    } = acceptance;
    let report = report_by_snapshots(stand.current(), ready.document(), begun.into);
    let receipt = Receipt {
        operation: case.operation.clone(),
        revision: told(stand.revision()),
        mode: work.mode,
        created: report.created,
        touched: report.touched,
        consequences: report.consequences,
        repeated: false,
        gesture: None,
    };
    let name = |unit| unit_name(unit, begun.into);
    let tied = |list: Vec<Tied>| -> Vec<Pulled> {
        let list = list.into_iter().map(|own| Pulled {
            unit: name(own.unit),
            with: own.with.map(name),
        });
        list.collect()
    };
    let accepted = AcceptedWork {
        from: begun.from,
        into: begun.into,
        at,
        receipt: receipt.clone(),
        taken: taken.into_iter().map(name).collect(),
        pulled: tied(pulled),
        left: tied(left),
        overruled: overruled.into_iter().map(name).collect(),
    };
    let kept = Kept::done(Arc::new(super::printed(&accepted)));
    let release = Release {
        ready,
        base: Moved::to(base, former),
        composed: Composed::remembering(receipt, kept, &begun.permits),
    };
    (accepted, release)
}
