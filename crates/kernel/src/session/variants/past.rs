//! История ветки и отмена чужой работы.
//!
//! Свою последнюю правку клиент снимает обычной отменой. Здесь — любую: владельцу надо уметь убрать сделанное программой, даже
//! если после неё правили другие. Проверка та же, что у отмены: держится за правку что-то более позднее — спор, и документ
//! прежний.
use super::{Halted, Session};
use crate::{
    clients::Link,
    detail::Detail,
    operations::Kept,
    reasons, record,
    rights::{Deed, Need, Permit},
    session::{
        bases::{Shift, Shifted},
        disputes::{Sight, refusal_of},
        lock::shielded,
        package::{Case, Closing, Composed, Halt, moves_on, report_by_snapshots},
        paging::{after_last, moved},
        state::{Inside, named, told},
    },
    time::Now,
};
use document::editor::{Author, Conflict, PastWork, Reverted, Reverting, Unwanted};
use operations::{Content, objects_changed};
use protocol::{
    ClientId, EditMode, EventBody, OperationId, PageOf, PastEdit, Reach, Read, Receipt, Refusal,
    RefusalCode, RevertWork, RevertedWork, Revision, Right, VariantId,
};
use std::{collections::BTreeSet, ops::Range, sync::Arc, time::UNIX_EPOCH};

struct Begun {
    author: Author,
    /// Чью работу отменяют.
    whose: Author,
    client: Option<ClientId>,
    permits: Vec<Permit>,
    world: u64,
    attempts: u32,
    sight: Sight,
}

/// Работа, которую предстоит отменить, и начала веток, которые вместе с ней сдвинутся.
struct Ground {
    work: Reverting,
    shifts: Vec<Shift>,
}

struct Release {
    reverted: Reverted,
    published: Vec<Revision>,
    shifted: Vec<Shifted>,
    undone: Vec<OperationId>,
    composed: Composed,
}

/// За эту работу держится более поздняя.
struct Held {
    conflict: Box<Conflict>,
    sight: Sight,
    needs: Vec<Need>,
}

fn no_such_edit() -> Refusal {
    Refusal::new(RefusalCode::NotFound)
        .because(reasons::HISTORY_NO_SUCH_EDIT)
        .in_field("edit")
}

impl Inside {
    /// Правки ветки, от новых к старым. Чего каждая коснулась, скажут уже снаружи: документы под замком не сравнивают.
    fn past_for(&mut self, link: Link, variant: VariantId, now: Now) -> Result<Past, Refusal> {
        let need = Need::new(Right::ReadProject)
            .in_variant(variant)
            .for_deed(&Deed::new("history.list", &variant.0));
        let _permit = self.hub.authorize(link, &need, now)?;
        let content = if self.detail_for(link, variant, now)? == Detail::Content {
            Content::Shown
        } else {
            Content::Hidden
        };
        let author = self.author_of(link)?;
        let people = self.people_by_author();
        let branch = self.branch(variant)?;
        let sources: BTreeSet<_> = branch.sources().collect();
        let mut seen = BTreeSet::new();
        for from in sources {
            if self.detail_for(link, from, now)? > Detail::Nothing {
                seen.insert(from);
            }
        }
        let branch = self.branch(variant)?;
        let past = branch.editor.past().rev().map(|edit| {
            let signature = edit.signature;
            let operation = signature.operation.as_ref();
            let revision = told(edit.revision);
            let edit_told = PastEdit {
                revision,
                client: people.get(&signature.author).copied(),
                is_yours: signature.author == author,
                operation: operation.and_then(|own| OperationId::new(own.as_str()).ok()),
                label: signature
                    .label
                    .as_deref()
                    .filter(|_| content == Content::Shown)
                    .map(str::to_owned),
                is_standing: edit.is_standing,
                // О ветке, которая от него закрыта, он не узнаёт и того, что она есть.
                from_variant: branch
                    .accepted_from(revision)
                    .filter(|from| seen.contains(from)),
                made_at: signature.made_at.and_then(|at| {
                    let since = at.duration_since(UNIX_EPOCH).ok()?;
                    Some(since.as_secs())
                }),
                touched: Vec::new(),
                touched_in_all: 0,
            };
            (edit_told, edit.work())
        });
        Ok(Past {
            edits: past.collect(),
            content,
            most: self.limits.objects_told,
        })
    }

    fn begin_revert(
        &mut self,
        case: &Case,
        work: RevertWork,
        now: Now,
    ) -> Result<(Begun, Ground), Halted> {
        let link = case.link;
        self.begin_deed(case, now)?;
        let variant = work.variant;
        let site = self.site(link, variant, now)?;
        let needs = [case.need(site.editing())];
        let foreseen = self.hub.foresee_all(link, &needs, now);
        foreseen.map_err(Halted::Told)?;
        let author = self.author_of(link)?;
        let whose = self.author_of_edit(variant, work.edit)?;
        if whose != author && !self.is_owner(link) {
            return Err(Refusal::new(RefusalCode::Forbidden)
                .because(reasons::HISTORY_NOT_YOURS)
                .in_field("edit")
                .into());
        }
        let ground = self.ground_of_revert(work, (whose, author))?;
        let permits = match work.mode {
            EditMode::Apply => self.hub.authorize_all(link, &needs, now),
            EditMode::DryRun => Ok(Vec::new()),
        };
        let begun = Begun {
            author,
            whose,
            client: self.people_by_author().get(&whose).copied(),
            permits: permits.map_err(Halted::Told)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, variant, now)?,
        };
        Ok((begun, ground))
    }

    /// Кто сделал правку, которая ещё стоит в документе.
    fn author_of_edit(&self, variant: VariantId, edit: Revision) -> Result<Author, Refusal> {
        let mut past = self.branch(variant)?.editor.past();
        let edit = past.find(|one| told(one.revision) == edit && one.is_standing);
        let edit = edit.ok_or_else(no_such_edit)?;
        Ok(edit.signature.author)
    }

    fn ground_of_revert(
        &self,
        work: RevertWork,
        (whose, by): (Author, Author),
    ) -> Result<Ground, Refusal> {
        let what = match work.reach {
            Reach::ThisEdit => Unwanted::Edit(named(work.edit)),
            Reach::FromHereOn => Unwanted::From(named(work.edit)),
        };
        let editor = &self.branch(work.variant)?.editor;
        let reverting = editor.work_of(whose, what, by).ok_or_else(no_such_edit)?;
        let published: Vec<_> = reverting.published().map(told).collect();
        Ok(Ground {
            shifts: self.branches.shifts_of(work.variant, &published),
            work: reverting,
        })
    }

    fn may_revert(&mut self, case: &Case, begun: &Begun, now: Now) -> Result<(), Halt<Held>> {
        self.recall(case, now)?;
        self.check_taken(case.link)?;
        self.check_world(begun.world)?;
        self.hub.confirm_all(&begun.permits, now)?;
        Ok(())
    }

    fn release_revert(
        &mut self,
        (case, work): (&Case, RevertWork),
        begun: &Begun,
        release: Release,
        now: Now,
    ) -> Result<Result<Receipt, Ground>, Halt<Held>> {
        let checked = self.may_revert(case, begun, now);
        let release = self.keep_if(checked, release)?;
        let whose = (begun.whose, begun.author);
        if !self.branches.stand_as_counted(&release.shifted) {
            self.spent.leave(release);
            return Ok(Err(self.ground_of_revert(work, whose)?));
        }
        let Release {
            reverted,
            published,
            shifted,
            undone,
            composed,
        } = release;
        let variant = work.variant;
        let signature = case.signature(begun.author, now).labelled(super::REVERT);
        let released = self.editor(variant)?.release_revert(reverted, &signature);
        let Ok(outcome) = released else {
            self.spent.leave((composed, shifted));
            return Ok(Err(self.ground_of_revert(work, whose)?));
        };
        let revision = told(outcome.revision());
        let of = begun.client;
        let body = move |touched| EventBody::Reverted {
            variant,
            revision,
            of,
            undone,
            touched,
        };
        record::undone(case.link.client(), &case.operation, (variant, revision));
        let receipt = self.announce(case, (variant, revision), composed, Some(body), now);
        self.follow_the_bases((variant, revision), &published, shifted, now);
        self.spent.leave(outcome);
        Ok(Ok(receipt))
    }
}

/// Правки, какими их застали, и что каждая сделала.
struct Past {
    edits: Vec<(PastEdit, PastWork)>,
    content: Content,
    /// Сколько объектов назвать у каждой.
    most: usize,
}

impl Past {
    /// Рассказ об этих правках. Документы сравнивают только у них: страница не платит за всю историю.
    fn told(&self, shown: Range<usize>) -> Vec<PastEdit> {
        let shown = self.edits[shown].iter();
        let told = shown.map(|(edit, work)| {
            let (before, after) = (work.before(), work.after());
            let (touched, in_all) = objects_changed(before, after, self.most, self.content);
            PastEdit {
                touched,
                touched_in_all: u64::try_from(in_all).unwrap_or(u64::MAX),
                ..edit.clone()
            }
        });
        told.collect()
    }
}

impl Session {
    pub(super) fn past_told(
        &self,
        link: Link,
        variant: VariantId,
    ) -> Result<Vec<PastEdit>, Refusal> {
        let past = self.within(|inside, now| inside.past_for(link, variant, now))?;
        shielded(|| past.told(0..past.edits.len()))
    }

    pub(super) fn past_page(&self, link: Link, read: &Read) -> Result<PageOf, Refusal> {
        let variant = read.place.variant;
        let (past, revision, event) = self.within(|inside, now| {
            let past = inside.past_for(link, variant, now)?;
            let event = inside.hub.last_event();
            Ok::<_, Refusal>((past, inside.revision(variant)?, event))
        })?;
        let page = read.page.as_ref();
        let number = |(edit, _): &(PastEdit, PastWork)| edit.revision.0;
        let (shown, next) = after_last(&past.edits, page, number, |last| {
            // Прочитанную последней успели отменить, вернуть или забыть: где её место, больше не узнать.
            let place = past.edits.iter().position(|row| number(row) == last);
            place.map(|place| place + 1).ok_or_else(moved)
        })?;
        let shown = shielded(|| past.told(shown))?;
        Ok(PageOf {
            place: read.place.clone(),
            revision,
            event,
            preview: None,
            against: None,
            items: super::printed(&shown),
            next,
        })
    }

    pub(super) fn revert(&self, case: &Case, work: RevertWork) -> Result<RevertedWork, Halted> {
        let case = &case.in_mode(work.mode);
        let done = self.revert_work_of(case, work);
        done.map_err(|halt| {
            halt.settled(|held| {
                let refusal = refusal_of(&held.conflict, &held.sight);
                self.close(case, Closing::on(held.needs, refusal))
            })
        })
    }

    fn revert_work_of(&self, case: &Case, work: RevertWork) -> Result<RevertedWork, Halt<Held>> {
        let begun = self.within(|inside, now| inside.begin_revert(case, work, now));
        let (begun, mut ground) = begun.map_err(Halt::widened)?;
        for _ in 0..begun.attempts {
            let Ground {
                work: reverting,
                shifts,
            } = ground;
            let prepared = shielded(|| {
                let reverted = reverting.prepare()?;
                let count = |shift: Shift| shift.count(reverting.knowledge());
                let shifted = shifts.into_iter().map(count).collect();
                Ok(prepared(
                    case,
                    work,
                    &begun,
                    &reverting,
                    (reverted, shifted),
                ))
            })?;
            let (told, release) = prepared.map_err(|conflict| {
                Halt::Failed(Box::new(Held {
                    conflict,
                    sight: begun.sight.clone(),
                    needs: begun.permits.iter().flat_map(Permit::needs).collect(),
                }))
            })?;
            if work.mode == EditMode::DryRun {
                return Ok(told);
            }
            let step = self
                .within(|inside, now| inside.release_revert((case, work), &begun, release, now))?;
            match step {
                Ok(receipt) => {
                    self.tidy();
                    return Ok(RevertedWork { receipt, ..told });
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
    work: RevertWork,
    begun: &Begun,
    reverting: &Reverting,
    (reverted, shifted): (Reverted, Vec<Shifted>),
) -> (RevertedWork, Release) {
    let after = reverted.ready().document();
    let report = report_by_snapshots(reverting.current(), after, work.variant);
    let receipt = Receipt {
        operation: case.operation.clone(),
        revision: told(reverting.revision()),
        mode: work.mode,
        created: report.created,
        touched: report.touched,
        consequences: report.consequences,
        repeated: false,
        gesture: None,
    };
    let names = reverting.operations();
    let undone = names.filter_map(|own| OperationId::new(own.as_str()).ok());
    let told_work = RevertedWork {
        variant: work.variant,
        client: begun.client,
        receipt: receipt.clone(),
        undone: undone.collect(),
    };
    let kept = Kept::done(Arc::new(super::printed(&told_work)));
    let release = Release {
        published: reverting.published().map(told).collect(),
        shifted,
        undone: told_work.undone.clone(),
        composed: Composed::remembering(receipt, kept, &begun.permits),
        reverted,
    };
    (told_work, release)
}
