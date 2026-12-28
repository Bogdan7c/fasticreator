//! Начало ветки: документ, от которого отсчитана её работа.
//!
//! Приняли часть работы — она становится частью начала, и сравнение её больше не показывает. Отменили принятие — начало обязано
//! вернуться, иначе принятое выглядело бы удалённым в родителе и при первом же обновлении пропало бы из самой ветки. Поэтому
//! рядом с началом лежат переходы: какая правка его сдвинула и куда вернётся, если её обратят.
//!
//! Переходы идут цепочкой: каждый начинается там, где кончился прошлый, а последний кончается нынешним началом. Правка живёт в
//! истории — живёт и её переход, поэтому снимки в нём входят в общий предел прошлого: память у них одна.
use super::{
    branches::Branches,
    state::{Inside, named, told},
};
use crate::{events::Cause, reasons, time::Now};
use document::{
    editor::Beside,
    model::{
        knowledge::Knowledge,
        project::{Project, Sides},
    },
};
use protocol::{Refusal, RefusalCode, Revision, VariantChange, VariantId};
use std::collections::{BTreeMap, BTreeSet};

/// Начало ветки.
pub(super) struct Base {
    pub document: Project,
    /// Которое оно по счёту: по нему узнают, что начало подвинули, пока работу готовили.
    pub number: u64,
    /// Версии самой ветки и её родителя, работа которых в начало уже вошла. Более ранние сравнивать с ним нельзя: принятое
    /// позже выглядело бы в них удалённым.
    since: Since,
    passages: Vec<Passage>,
}

#[derive(Clone, Copy)]
struct Since {
    own: Revision,
    parents: Revision,
}

/// Куда вернётся начало, если правку обратят.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// К прежнему: принесённая работа из него уйдёт.
    Back,
    /// К более позднему: отменённая работа в нём снова будет.
    Forward,
}

impl Way {
    const fn turned(self) -> Self {
        match self {
            Self::Back => Self::Forward,
            Self::Forward => Self::Back,
        }
    }
}

/// Правка, которая сдвинула начало.
///
/// Снимки начала стоят цепочкой: от самого раннего, куда вернёт первый переход, до нынешнего. Платят за каждый один раз: за тот,
/// куда переход возвращает, — он сам, а за тот, к которому привёл, — только если дальше в цепочке стоит уже другой.
#[derive(Clone)]
struct Passage {
    /// Которым стало начало вместе с ней. Второго такого перехода нет.
    number: u64,
    /// В чьей истории она лежит и какой версией вышла в последний раз.
    variant: VariantId,
    revision: Revision,
    /// Каким начало стало вместе с ней и каким вернётся, если её обратить.
    reached: Project,
    back: Project,
    way: Way,
    /// Чем то, куда начало вернётся, тяжелее того, каким оно стало.
    weight: Beside,
    /// Чем то, каким оно стало, тяжелее следующего снимка в цепочке. Пока за переходом идёт следующий, это один и тот же
    /// снимок, и держать нечего; а ушёл следующий — между ними остаётся разрыв.
    gap: Beside,
}

/// Начало, каким его взяли из-под замка.
#[derive(Clone)]
pub(super) struct TakenBase {
    pub document: Project,
    pub number: u64,
}

/// Новое начало и вес прежнего, которое теперь помнит только переход.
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
            document,
            number: 0,
            since: Since { own, parents },
            passages: Vec::new(),
        }
    }

    /// Работа родителя вошла в начало до этой его версии.
    pub const fn stands_on(&mut self, parents: Revision) {
        self.since.parents = parents;
    }

    pub fn taken(&self) -> TakenBase {
        TakenBase {
            document: self.document.clone(),
            number: self.number,
        }
    }

    #[cfg(test)]
    pub const fn passages_kept(&self) -> usize {
        self.passages.len()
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
}

/// Начало, которое сдвинется, когда обратят правки, принёсшие в него чужую работу.
pub(super) struct Shift {
    /// Чьё оно.
    child: VariantId,
    base: TakenBase,
    /// Обращаемые переходы, от последнего к первому: так начало и отступает.
    passages: Vec<Passage>,
    parting: Vec<Parting>,
}

/// Переход, за которым стоит обращаемый: когда тот уйдёт, соседом станет другой снимок.
struct Parting {
    number: u64,
    reached: Project,
    /// Снимок, который встанет следом.
    next: Project,
}

/// Посчитанный сдвиг.
pub(super) struct Shifted {
    child: VariantId,
    /// При каком начале его считали.
    number: u64,
    base: Moved,
    /// Куда начало вернётся, если обратят и это.
    way: Way,
    /// Разрывы, которые останутся за переходами с такими номерами.
    gaps: BTreeMap<u64, Beside>,
}

impl Shift {
    /// Считает новое начало. Это обход документа: зовут вне замка.
    pub fn count(self, knowledge: &Knowledge) -> Shifted {
        let former = self.base.document;
        let parting = self.parting.iter();
        let gaps = parting.map(|one| (one.number, Beside::of(&one.reached, &one.next)));
        let gaps = gaps.collect();
        let mut document = former.clone();
        let mut way = Way::Back;
        for passage in self.passages {
            way = passage.way;
            if document.is_same(&passage.reached) {
                document = passage.back;
                continue;
            }
            // После этого принятия было ещё одно. Из начала уходит только то, что принесла обращаемая правка.
            let sides = Sides {
                base: &passage.reached,
                ours: &document,
                theirs: &passage.back,
            };
            // Разошлось — берут то из двух, что старше. Старое начало безопасно: то, что с тех пор стало одинаковым в обеих
            // ветках, сравнение узнаёт само, а начало новее настоящего теряло бы работу.
            document = match (sides.merge_starts(knowledge), way) {
                (Some(merged), _) => merged,
                (None, Way::Back) => passage.back,
                (None, Way::Forward) => document,
            };
        }
        Shifted {
            child: self.child,
            number: self.base.number,
            base: Moved::to(document, &former),
            way: way.turned(),
            gaps,
        }
    }
}

impl Branches {
    /// Начала, которые сдвинутся, если в ветке `variant` обратить правки, вышедшие версиями `published`.
    pub fn shifts_of(&self, variant: VariantId, published: &[Revision]) -> Vec<Shift> {
        let shifts = self.each_grown().filter_map(|(child, grown)| {
            let is_over =
                |one: &&Passage| one.variant == variant && published.contains(&one.revision);
            let mut passages = Vec::new();
            let mut parting = Vec::new();
            // Новый переход встанет в конец и вернёт к нынешнему началу: за последним оставшимся пойдёт оно.
            let mut next = &grown.base.document;
            let mut is_after_over = false;
            for passage in grown.base.passages.iter().rev() {
                if is_over(&passage) {
                    passages.push(passage.clone());
                    is_after_over = true;
                    continue;
                }
                if std::mem::take(&mut is_after_over) {
                    parting.push(Parting {
                        number: passage.number,
                        reached: passage.reached.clone(),
                        next: next.clone(),
                    });
                }
                next = &passage.back;
            }
            (!passages.is_empty()).then(|| Shift {
                child,
                base: grown.base.taken(),
                passages,
                parting,
            })
        });
        shifts.collect()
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
    /// Правки, вышедшие в `variant` версиями `published`, обращены версией `released`: начала веток идут за ними, а кто ветки
    /// сравнивал, узнаёт, что делать это надо заново.
    ///
    /// Сколько бы правок ни обратили разом, запись в истории теперь одна, и переход при ней один: её отмена вернёт начало прямо
    /// туда, где оно стояло.
    pub fn follow_the_bases(
        &mut self,
        (variant, released): (VariantId, Revision),
        published: &[Revision],
        shifted: Vec<Shifted>,
        now: Now,
    ) {
        for Shifted {
            child,
            base,
            way,
            gaps,
            ..
        } in shifted
        {
            let is_over =
                |one: &Passage| one.variant == variant && published.contains(&one.revision);
            self.drop_passages(child, is_over, gaps);
            let Some(grown) = self.branches.grown_mut(child) else {
                self.spent.leave(base);
                continue;
            };
            if grown.parent == variant {
                grown.base.since.parents = released;
            } else {
                grown.base.since.own = released;
            }
            self.put_base(child, base, (variant, released), way);
            self.tell_variant(Cause::kernel(), child, VariantChange::Accepted, now);
        }
    }

    /// Работу приняли: начало выросшей ветки сдвигается, а переход помнят, пока его помнит история.
    pub fn move_base(&mut self, child: VariantId, base: Moved, passed: Passed) {
        let Some(grown) = self.branches.grown_mut(child) else {
            self.spent.leave(base);
            return;
        };
        grown.base.since = if passed.from == child {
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
        self.put_base(child, base, (passed.into, passed.released), Way::Back);
    }

    /// Ставит новое начало и кладёт переход к нему при правке, вышедшей в `variant` версией `revision`.
    fn put_base(
        &mut self,
        child: VariantId,
        base: Moved,
        (variant, revision): (VariantId, Revision),
        way: Way,
    ) {
        let Moved { to, weight } = base;
        if let Some(holder) = self.branches.get_mut(variant) {
            holder.editor.hold_beside(named(revision), &weight);
        }
        let Some(grown) = self.branches.grown_mut(child) else {
            return;
        };
        let base = &mut grown.base;
        let back = std::mem::replace(&mut base.document, to);
        base.number += 1;
        base.passages.push(Passage {
            number: base.number,
            variant,
            revision,
            reached: base.document.clone(),
            back,
            way,
            weight,
            gap: Beside::default(),
        });
        self.branches.touch();
    }

    /// Убирает переходы, которые больше не понадобятся. Перед ушедшим остаётся разрыв. Сколько в нём, знает `gaps`, а не
    /// взвесили заранее — в нём всё, что держал ушедший: больше там быть не может. Освобождают снимки вне замка.
    fn drop_passages(
        &mut self,
        child: VariantId,
        is_over: impl Fn(&Passage) -> bool,
        mut gaps: BTreeMap<u64, Beside>,
    ) {
        let Some(grown) = self.branches.grown_mut(child) else {
            return;
        };
        if !grown.base.passages.iter().any(&is_over) {
            return;
        }
        let mut kept: Vec<Passage> = Vec::with_capacity(grown.base.passages.len());
        let mut dropped = Vec::new();
        // За кем разрыв уже поставлен: следующие ушедшие подряд в него входят.
        let mut settled = None;
        for passage in std::mem::take(&mut grown.base.passages) {
            if !is_over(&passage) {
                kept.push(passage);
                continue;
            }
            if let Some(holder) = self.branches.get_mut(passage.variant) {
                let revision = named(passage.revision);
                holder.editor.let_go_beside(revision, &passage.weight);
                holder.editor.let_go_beside(revision, &passage.gap);
            }
            let last = kept.last_mut();
            if let Some(last) = last.filter(|last| settled != Some(last.number)) {
                let gap = if let Some(gap) = gaps.remove(&last.number) {
                    settled = Some(last.number);
                    gap
                } else {
                    let mut gap = last.gap.clone();
                    gap.absorb(passage.weight.clone());
                    gap.absorb(passage.gap.clone());
                    gap
                };
                if let Some(holder) = self.branches.get_mut(last.variant) {
                    let revision = named(last.revision);
                    holder.editor.let_go_beside(revision, &last.gap);
                    holder.editor.hold_beside(revision, &gap);
                }
                last.gap = gap;
            }
            dropped.push(passage);
        }
        if let Some(grown) = self.branches.grown_mut(child) {
            grown.base.passages = kept;
        }
        self.spent.leave(dropped);
    }

    /// Ветку убирают: снимки её начала больше не держит ни чья история.
    pub fn let_go_of_the_base(&mut self, child: VariantId) {
        self.drop_passages(child, |_| true, BTreeMap::new());
    }

    /// История ветки `variant` забыла правки: обратить их больше нельзя, и переходы при них не нужны.
    pub fn forget_with_history(&mut self, variant: VariantId) {
        let grown = self.branches.each_grown();
        let concerned = grown.filter(|(_, grown)| {
            let mut passages = grown.base.passages.iter();
            passages.any(|one| one.variant == variant)
        });
        let concerned: Vec<_> = concerned.map(|(child, _)| child).collect();
        let Some(branch) = self.branches.get(variant).filter(|_| !concerned.is_empty()) else {
            return;
        };
        let known = branch.editor.past().map(|edit| told(edit.revision));
        let known: BTreeSet<_> = known.collect();
        for child in concerned {
            let is_forgotten =
                |one: &Passage| one.variant == variant && !known.contains(&one.revision);
            self.drop_passages(child, is_forgotten, BTreeMap::new());
        }
    }
}
