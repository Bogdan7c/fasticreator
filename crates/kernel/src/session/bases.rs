//! Начало ветки: документ, от которого отсчитана её работа.
//!
//! Приняли часть работы — она становится частью начала, и сравнение её больше не показывает. Отменили принятие — начало обязано
//! вернуться, иначе принятое выглядело бы удалённым в родителе и при первом же обновлении пропало бы из самой ветки. Поэтому
//! рядом с началом лежат переходы: какая правка его сдвинула и куда вернётся, если её обратят.
use super::{
    branches::Branches,
    state::{Inside, told},
};
use crate::{events::Cause, reasons, time::Now};
use document::model::{
    knowledge::Knowledge,
    project::{Project, Sides},
};
use protocol::{Refusal, RefusalCode, Revision, VariantChange, VariantId};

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

/// Правка, которая сдвинула начало.
#[derive(Clone)]
struct Passage {
    /// В чьей истории она лежит и какой версией вышла в последний раз.
    variant: VariantId,
    revision: Revision,
    /// Каким начало стало вместе с ней и каким вернётся, если её обратить.
    reached: Project,
    back: Project,
}

/// Начало, каким его взяли из-под замка.
#[derive(Clone)]
pub(super) struct TakenBase {
    pub document: Project,
    pub number: u64,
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

    pub fn taken(&self) -> TakenBase {
        TakenBase {
            document: self.document.clone(),
            number: self.number,
        }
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

    /// Работу приняли: начало сдвинулось вместе с ней. Прежнее отдаёт, чтобы освободить его вне замка.
    fn moves(&mut self, to: Project, passed: Passed) -> Project {
        let back = std::mem::replace(&mut self.document, to);
        self.number += 1;
        self.passages.push(Passage {
            variant: passed.into,
            revision: passed.released,
            reached: self.document.clone(),
            back: back.clone(),
        });
        back
    }
}

/// Начало, которое сдвинется, когда обратят правки, принёсшие в него чужую работу.
pub(super) struct Shift {
    /// Чьё оно.
    child: VariantId,
    base: TakenBase,
    /// Переходы, по порядку обращения.
    passages: Vec<Passage>,
}

/// Посчитанный сдвиг.
pub(super) struct Shifted {
    child: VariantId,
    /// При каком начале его считали.
    number: u64,
    to: Project,
}

impl Shift {
    /// Считает новое начало. Это обход документа: зовут вне замка.
    pub fn count(self, knowledge: &Knowledge) -> Shifted {
        let mut document = self.base.document;
        for Passage { reached, back, .. } in self.passages {
            if document.is_same(&reached) {
                document = back;
                continue;
            }
            // После этого принятия было ещё одно. Из начала уходит только то, что принесла обращаемая правка.
            let sides = Sides {
                base: &reached,
                ours: &document,
                theirs: &back,
            };
            // Не разошлось — берут прежнее начало целиком. Старое начало безопасно: то, что с тех пор стало одинаковым в обеих
            // ветках, сравнение узнаёт само, а начало новее настоящего теряло бы работу.
            document = sides.merge(knowledge).unwrap_or(back);
        }
        Shifted {
            child: self.child,
            number: self.base.number,
            to: document,
        }
    }
}

impl Branches {
    /// Начала, которые сдвинутся, если в ветке `variant` обратить правки, вышедшие версиями `published`, в таком порядке.
    pub fn shifts_of(&self, variant: VariantId, published: &[Revision]) -> Vec<Shift> {
        let shifts = self.each_grown().filter_map(|(child, grown)| {
            let own = published.iter().filter_map(|revision| {
                let mut passages = grown.base.passages.iter();
                passages.find(|one| one.variant == variant && one.revision == *revision)
            });
            let passages: Vec<_> = own.cloned().collect();
            (!passages.is_empty()).then(|| Shift {
                child,
                base: grown.base.taken(),
                passages,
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
    pub fn follow_the_bases(
        &mut self,
        (variant, released): (VariantId, Revision),
        published: &[Revision],
        shifted: Vec<Shifted>,
        now: Now,
    ) {
        if let Some(branch) = self.branches.get_mut(variant) {
            for was in published {
                branch.renumber(*was, released);
            }
        }
        for Shifted { child, to, .. } in shifted {
            let Some(grown) = self.branches.grown_mut(child) else {
                self.spent.leave(to);
                continue;
            };
            let is_parent = grown.parent == variant;
            let base = &mut grown.base;
            for passage in &mut base.passages {
                if passage.variant == variant && published.contains(&passage.revision) {
                    // Обратят и это — всё вернётся.
                    passage.revision = released;
                    std::mem::swap(&mut passage.reached, &mut passage.back);
                }
            }
            if is_parent {
                base.since.parents = released;
            } else {
                base.since.own = released;
            }
            base.number += 1;
            let former = std::mem::replace(&mut base.document, to);
            self.spent.leave(former);
            self.branches.touch();
            self.tell_variant(Cause::kernel(), child, VariantChange::Accepted, now);
        }
    }

    /// Работу приняли: начало выросшей ветки сдвигается к `to`, а переход запоминают, пока его помнит история.
    pub fn move_base(&mut self, child: VariantId, to: Project, passed: Passed) {
        let Some(grown) = self.branches.grown_mut(child) else {
            self.spent.leave(to);
            return;
        };
        let former = grown.base.moves(to, passed);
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
        self.spent.leave(former);
        self.forget_old_passages(child);
        self.branches.touch();
    }

    /// История забыла правку — обратить её больше нельзя, и переход не нужен.
    fn forget_old_passages(&mut self, child: VariantId) {
        let Some(grown) = self.branches.grown(child) else {
            return;
        };
        let is_known = |passage: &Passage| {
            let branch = self.branches.get(passage.variant);
            let mut past = branch.into_iter().flat_map(|branch| branch.editor.past());
            past.any(|edit| told(edit.revision) == passage.revision)
        };
        let gone: Vec<Revision> = {
            let old = grown.base.passages.iter().filter(|one| !is_known(one));
            old.map(|one| one.revision).collect()
        };
        if let Some(grown) = self.branches.grown_mut(child) {
            let passages = &mut grown.base.passages;
            let old: Vec<_> = passages
                .extract_if(.., |one| gone.contains(&one.revision))
                .collect();
            self.spent.leave_all(old);
        }
    }
}
