//! Начало ветки: документ, от которого отсчитана её работа.
//!
//! Приняли часть работы — она становится частью начала, и сравнение её больше не показывает. Отменили принятие — начало обязано
//! вернуться, иначе принятое выглядело бы удалённым в родителе и при первом же обновлении пропало бы из самой ветки.
//!
//! Поэтому начало не чинят, а складывают: из корня и по порядку из приёмов, которые сейчас в силе. Отменённого приёма в этой сумме просто
//! нет, как бы и в каком порядке их ни отменяли, а вернули — он снова на своём месте. Поменяли одно и то же двое — верх у позднего.
//!
//! Правка истории живёт — живёт и её приём: его ещё можно снять. Забыли правку — снять его больше нечем: первый в списке уходит в корень, а
//! отменённый исчезает. Историю чистят у каждого автора свою, и забытый может стоять за живым. Такой остаётся на месте: в корне его перекрыл
//! бы ранний, а склей его с соседом — пропало бы то, что они поменяли туда и обратно. Уходит он вместе с тем, кто перед ним.
//!
//! Снимки приёмов входят в общий предел прошлого: память у них с историей одна.
use super::{
    branches::Branches,
    state::{Inside, named, told},
};
use crate::{events::Cause, reasons, time::Now};
use document::{
    editor::{Author, Beside},
    model::{
        knowledge::Knowledge,
        project::{Project, Sides},
    },
};
use protocol::{Refusal, RefusalCode, Revision, VariantChange, VariantId};
use std::collections::BTreeSet;

/// Начало ветки.
pub(super) struct Base {
    /// Что было до первого из приёмов, которые ещё помнят.
    root: Project,
    /// Приёмы по порядку, снятые тоже.
    steps: Vec<Step>,
    /// Которое начало по счёту: по нему узнают, что его подвинули, пока работу готовили.
    pub number: u64,
    /// Версии самой ветки и её родителя, работа которых в начало уже вошла. Более ранние сравнивать с ним нельзя: принятое
    /// позже выглядело бы в них удалённым.
    since: Since,
}

#[derive(Clone, Copy)]
struct Since {
    own: Revision,
    parents: Revision,
}

/// Правка истории: в чьей она и какой версией вышла в последний раз.
type Lever = (VariantId, Revision);

/// Приём, который помнят.
struct Step {
    /// Второго такого у ветки нет.
    number: u64,
    change: Change,
    /// Правка, которая его снимет или вернёт. `None` — её забыли, и он останется каким есть.
    lever: Option<Lever>,
    /// Чем его снимки тяжелее соседних.
    weight: Beside,
    /// С какой правкой этот вес забудут. За забытого платит тот, кто перед ним: пока его могут снять, держат и этого.
    paid_by: Option<Lever>,
}

/// Что приём сделал с началом.
#[derive(Clone)]
struct Change {
    /// Каким начало было, когда принимали, и каким стало.
    from: Project,
    to: Project,
    is_standing: bool,
    /// Каким начало стоит после него сейчас.
    now: Project,
}

impl Change {
    /// Начало `before` вместе с этим приёмом.
    fn over(&self, before: &Project, knowledge: &Knowledge) -> Project {
        if !self.is_standing {
            return before.clone();
        }
        // Начало перед ним могли сложить заново, и вышло такое же, только в памяти это уже другой документ. Слияние вместо готового итога
        // тогда нельзя: пустую дорожку, которую убрал приём, оно за перемену не считает и вернуло бы её.
        if before.is_same(&self.from) || *before == self.from {
            return self.to.clone();
        }
        // Раньше него что-то сняли или вернули.
        let sides = Sides {
            base: &self.from,
            ours: &self.to,
            theirs: before,
        };
        sides.merge_starts(knowledge)
    }
}

/// Начало, каким его взяли из-под замка.
#[derive(Clone)]
pub(super) struct TakenBase {
    pub document: Project,
    pub number: u64,
}

/// Новое начало и вес прежнего, которое теперь помнит только приём.
pub(super) struct Moved {
    to: Project,
    weight: Beside,
}

impl Moved {
    /// Взвешивает прежнее: это обход документа, и зовут его вне замка.
    pub fn to(to: Project, former: &Project) -> Self {
        Self {
            weight: Beside::of(former, &to),
            to,
        }
    }
}

/// Работа, которую приняли: откуда, куда и какими версиями.
#[derive(Clone, Copy)]
pub(super) struct Passed {
    pub from: VariantId,
    /// Версия `from`, из которой её взяли.
    pub at: Revision,
    pub into: VariantId,
    /// Версия `into`, которой она вышла.
    pub released: Revision,
}

impl Base {
    /// Начало новой ветки. `own` — её первая версия, `parents` — версия родителя, от которой она выросла.
    pub const fn new(document: Project, own: Revision, parents: Revision) -> Self {
        Self {
            root: document,
            steps: Vec::new(),
            number: 0,
            since: Since { own, parents },
        }
    }

    pub fn document(&self) -> &Project {
        self.steps
            .last()
            .map_or(&self.root, |step| &step.change.now)
    }

    /// Работа родителя вошла в начало до этой его версии.
    pub const fn stands_on(&mut self, parents: Revision) {
        self.since.parents = parents;
    }

    pub fn taken(&self) -> TakenBase {
        TakenBase {
            document: self.document().clone(),
            number: self.number,
        }
    }

    #[cfg(test)]
    pub const fn steps_kept(&self) -> usize {
        self.steps.len()
    }

    /// Стоит ли за этой правкой приём: отменят её — сдвинется и начало.
    fn leans_on(&self, edit: Lever) -> bool {
        self.steps.iter().any(|step| step.lever == Some(edit))
    }

    /// Можно ли брать работу из версии `at`: не раньше ли она того, что уже приняли.
    pub fn check_not_before(&self, at: Revision, is_from_child: bool) -> Result<(), Refusal> {
        let since = if is_from_child {
            self.since.own
        } else {
            self.since.parents
        };
        if at >= since {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Conflict)
            .because(reasons::VARIANT_WORK_MOVED_ON)
            .in_field("at")
            .with("revision", since.0))
    }

    /// Каким начало станет, когда обратят правки `levers`. `None` — приёмов за ними нет.
    fn shift(&self, child: VariantId, levers: &BTreeSet<Lever>) -> Option<Shift> {
        let is_turned = |step: &Step| step.lever.is_some_and(|lever| levers.contains(&lever));
        let first = self.steps.iter().position(is_turned)?;
        // Сосед перед первым из них свой вид не меняет, но весит теперь иначе.
        let from = first.saturating_sub(1);
        let before = from.checked_sub(1);
        let before = before.map_or(&self.root, |at| &self.steps[at].change.now);
        let changes = self.steps[from..].iter().map(|step| {
            let change = step.change.clone();
            let is_standing = change.is_standing != is_turned(step);
            (
                step.number,
                Change {
                    is_standing,
                    ..change
                },
            )
        });
        Some(Shift {
            child,
            number: self.number,
            before: before.clone(),
            changes: changes.collect(),
        })
    }

    /// Забывает то, что больше не снять и не вернуть. Документов не обходит.
    fn forget(&mut self, is_forgotten: impl Fn(Lever) -> bool) -> Vec<Step> {
        for step in &mut self.steps {
            step.lever = step.lever.filter(|lever| !is_forgotten(*lever));
        }
        let is_lost = |step: &mut Step| step.lever.is_none() && !step.change.is_standing;
        let mut gone: Vec<Step> = self.steps.extract_if(.., is_lost).collect();
        let settled = self.steps.iter().position(|step| step.lever.is_some());
        let settled = settled.unwrap_or(self.steps.len());
        if let Some(last) = settled.checked_sub(1) {
            self.root = self.steps[last].change.now.clone();
        }
        gone.extend(self.steps.drain(..settled));
        gone
    }
}

/// Начало, которое станет другим, когда обратят правки истории.
pub(super) struct Shift {
    /// Чьё оно.
    child: VariantId,
    /// При каком начале его взяли.
    number: u64,
    /// Начало перед первым из этих приёмов.
    before: Project,
    /// Приёмы, какими они станут: одни сняты, другие возвращены. Каким после каждого выйдет начало, ещё не посчитано.
    changes: Vec<(u64, Change)>,
}

/// Посчитанный сдвиг.
pub(super) struct Shifted {
    child: VariantId,
    number: u64,
    changes: Vec<(u64, Change, Beside)>,
}

impl Shift {
    /// Складывает начало заново. Это обход документа: зовут вне замка.
    pub fn count(self, knowledge: &Knowledge) -> Shifted {
        let mut changes = self.changes;
        let mut now = self.before.clone();
        for (_, change) in &mut changes {
            now = change.over(&now, knowledge);
            change.now = now.clone();
        }
        let weights = weights_of(&self.before, &changes);
        let changes = changes.into_iter().zip(weights);
        Shifted {
            child: self.child,
            number: self.number,
            changes: changes
                .map(|((number, change), weight)| (number, change, weight))
                .collect(),
        }
    }
}

/// Чем снимки каждого приёма тяжелее соседних. Каждый снимок взвешивают один раз: лежит он и у соседа — платит за него сосед.
fn weights_of(before: &Project, changes: &[(u64, Change)]) -> Vec<Beside> {
    let document = changes.last().map_or(before, |(_, change)| &change.now);
    let (mut next, mut next_now) = (document, document);
    let mut weights = Vec::with_capacity(changes.len());
    for (at, (_, change)) in changes.iter().enumerate().rev() {
        let Change { from, to, now, .. } = change;
        let mut weight = Beside::default();
        if change.is_standing {
            weight.absorb(Beside::of(from, to));
            weight.absorb(Beside::of(to, next));
            // Начало после него сложили заново, и такого снимка нет больше ни у кого.
            if !now.is_same(to) && !now.is_same(next) {
                weight.absorb(Beside::of(now, next_now));
            }
            next = from;
        } else {
            let before = at.checked_sub(1).map_or(before, |at| &changes[at].1.now);
            weight.absorb(Beside::of(to, from));
            weight.absorb(Beside::of(from, before));
        }
        next_now = now;
        weights.push(weight);
    }
    weights.reverse();
    weights
}

impl Branches {
    /// Начала, которые сдвинутся, если в ветке `variant` обратить правки, вышедшие версиями `published`.
    pub fn shifts_of(&self, variant: VariantId, published: &[Revision]) -> Vec<Shift> {
        let levers: BTreeSet<Lever> = published.iter().map(|own| (variant, *own)).collect();
        let shifts = self.each_grown();
        shifts
            .filter_map(|(child, grown)| grown.base.shift(child, &levers))
            .collect()
    }

    /// Все ли начала стоят там же, где стояли, когда сдвиг считали. Убранной ветке двигать уже нечего.
    pub fn stand_as_counted(&self, shifted: &[Shifted]) -> bool {
        shifted.iter().all(|one| {
            let grown = self.grown(one.child);
            grown.is_none_or(|grown| grown.base.number == one.number)
        })
    }
}

impl Inside {
    /// Дописать ли новую правку автора к той, что выпустила версию `since`. Последняя ли она и чья — знает ещё и сама история.
    ///
    /// К правке, которой приняли работу ветки, не дописывают: начало ветки узнаёт её по версии, а у дописанной версия новая. Отмена вернула бы документ, но не
    /// начало, и принятое больше никто бы не предложил. У дописанного тогда своя отмена.
    pub fn may_complete(&self, variant: VariantId, author: Author, since: Revision) -> bool {
        let is_last = self.revision(variant).is_ok_and(|last| last == since);
        let mut grown = self.branches.each_grown();
        is_last
            && !self.hands.contains_key(&author)
            && !grown.any(|(_, grown)| grown.base.leans_on((variant, since)))
    }

    /// Правки, вышедшие в `variant` версиями `published`, обращены версией `released`: начала веток идут за ними, а кто ветки
    /// сравнивал, узнаёт, что делать это надо заново.
    ///
    /// Сколько бы правок ни обратили разом, запись в истории теперь одна, и снимет или вернёт она сразу все их приёмы.
    pub fn follow_the_bases(
        &mut self,
        (variant, released): Lever,
        published: &[Revision],
        shifted: Vec<Shifted>,
        now: Now,
    ) {
        let turned: BTreeSet<Lever> = published.iter().map(|own| (variant, *own)).collect();
        for Shifted { child, changes, .. } in shifted {
            let Some(grown) = self.branches.grown_mut(child) else {
                self.spent.leave(changes);
                continue;
            };
            if grown.parent == variant {
                grown.base.since.parents = released;
            } else {
                grown.base.since.own = released;
            }
            grown.base.number += 1;
            let mut steps = std::mem::take(&mut grown.base.steps);
            let mut former = Vec::with_capacity(changes.len());
            let mut counted = changes.into_iter().peekable();
            // Оба списка стоят по порядку: проходят их один раз, сколько бы приёмов ни помнили.
            for step in &mut steps {
                // Пока считали, какой-то могли и забыть: он уже в корне или нигде.
                former.extend(std::iter::from_fn(|| {
                    counted.next_if(|(number, ..)| *number < step.number)
                }));
                if let Some((number, change, weight)) =
                    counted.next_if(|(number, ..)| *number == step.number)
                {
                    self.let_go_of(step);
                    let change = std::mem::replace(&mut step.change, change);
                    let weight = std::mem::replace(&mut step.weight, weight);
                    former.push((number, change, weight));
                }
                if step.lever.is_some_and(|lever| turned.contains(&lever)) {
                    step.lever = Some((variant, released));
                }
            }
            former.extend(counted);
            self.spent.leave(former);
            self.put_steps(child, steps);
            self.branches.touch();
            self.tell_variant(Cause::kernel(), child, VariantChange::Accepted, now);
        }
    }

    /// Работу приняли: у начала выросшей ветки стало одним приёмом больше.
    pub fn move_base(&mut self, child: VariantId, base: Moved, passed: Passed) {
        let Some(grown) = self.branches.grown_mut(child) else {
            self.spent.leave(base);
            return;
        };
        let own = &mut grown.base;
        own.since = if passed.from == child {
            Since {
                own: passed.at,
                parents: passed.released,
            }
        } else {
            Since {
                own: passed.released,
                parents: passed.at,
            }
        };
        let Moved { to, weight } = base;
        let from = own.document().clone();
        own.number += 1;
        let step = Step {
            number: own.number,
            change: Change {
                from,
                now: to.clone(),
                to,
                is_standing: true,
            },
            lever: Some((passed.into, passed.released)),
            weight,
            paid_by: None,
        };
        let mut steps = std::mem::take(&mut own.steps);
        steps.push(step);
        self.put_steps(child, steps);
        self.branches.touch();
    }

    /// Кладёт приёмы на место и приписывает вес каждого той правке, с которой его забудут.
    fn put_steps(&mut self, child: VariantId, mut steps: Vec<Step>) {
        let mut payer = None;
        for step in &mut steps {
            payer = step.lever.or(payer);
            if step.paid_by == payer {
                continue;
            }
            self.let_go_of(step);
            if let Some((variant, revision)) = payer
                && let Some(holder) = self.branches.get_mut(variant)
            {
                holder.editor.hold_beside(named(revision), &step.weight);
                step.paid_by = payer;
            }
        }
        if let Some(grown) = self.branches.grown_mut(child) {
            grown.base.steps = steps;
        }
    }

    /// За снимки этого приёма больше никто не платит.
    fn let_go_of(&mut self, step: &mut Step) {
        if let Some((variant, revision)) = step.paid_by.take()
            && let Some(holder) = self.branches.get_mut(variant)
        {
            holder.editor.let_go_beside(named(revision), &step.weight);
        }
    }

    /// Правок, о которых `is_forgotten`, история больше не помнит. Освобождают снимки вне замка.
    fn forget_steps(&mut self, child: VariantId, is_forgotten: impl Fn(Lever) -> bool) {
        let Some(grown) = self.branches.grown_mut(child) else {
            return;
        };
        let mut gone = grown.base.forget(is_forgotten);
        let steps = std::mem::take(&mut grown.base.steps);
        for step in &mut gone {
            self.let_go_of(step);
        }
        self.put_steps(child, steps);
        self.spent.leave(gone);
    }

    /// Ветку убирают: снимки её начала больше не держит ничья история.
    pub fn let_go_of_the_base(&mut self, child: VariantId) {
        self.forget_steps(child, |_| true);
    }

    /// История ветки `variant` забыла правки: обратить их больше нельзя.
    pub fn forget_with_history(&mut self, variant: VariantId) {
        let is_own = |step: &Step| step.lever.is_some_and(|(own, _)| own == variant);
        let grown = self.branches.each_grown();
        let concerned = grown.filter(|(_, grown)| grown.base.steps.iter().any(is_own));
        let concerned: Vec<_> = concerned.map(|(child, _)| child).collect();
        let Some(branch) = self.branches.get(variant).filter(|_| !concerned.is_empty()) else {
            return;
        };
        let known = branch.editor.past().map(|edit| told(edit.revision));
        let known: BTreeSet<_> = known.collect();
        for child in concerned {
            self.forget_steps(child, |(own, revision)| {
                own == variant && !known.contains(&revision)
            });
        }
    }
}
