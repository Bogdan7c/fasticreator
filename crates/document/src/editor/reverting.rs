//! Отмена чужой работы: одной правки другого клиента или всего, что он сделал с какой-то версии.
//!
//! Правки обращают от последней к первой, и каждую — так же, как свою ([`super::history_step`]): слиянием, где чужие записи
//! после неё не затираются. Держится за неё что-то более позднее — это спор, и не отменяется ничего. Итог ложится одной
//! записью того, кто отменял: своим Ctrl+Z он вернёт всё сразу, а у автора эти правки из отмены уходят.
use super::{
    aside::{Outdated, Ready, Standpoint},
    author::{Author, Operation, Signature},
    batch::ensure_sound,
    conflict::{Conflict, Contested},
    controller::EditorController,
    history::{EntryNumber, PastEdit, Reversal},
    history_step::note_contested,
    outcome::{CommandOutcome, DocumentChange, DocumentRevision},
    publish::Prepared,
    versions::LastWrite,
};
use crate::model::{
    knowledge::Knowledge,
    labour,
    project::{Place, Project, Sides},
};

/// Какую работу отменяют. Правку зовут версией, которой она вышла в последний раз ([`PastEdit::revision`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unwanted {
    /// Одну эту.
    Edit(DocumentRevision),
    /// Её и всё, что автор сделал после неё и что ещё стоит в документе.
    From(DocumentRevision),
}

/// Работа, которую предстоит отменить, и всё, что для этого нужно. Копия стоит нескольких указателей.
#[derive(Debug, Clone)]
pub struct Reverting {
    whose: Author,
    /// От последней к первой.
    edits: Vec<Reversal>,
    stand: Standpoint,
}

/// Подготовленная отмена.
#[derive(Debug, Clone)]
pub struct Reverted {
    ready: Ready,
    edits: Vec<EntryNumber>,
}

impl Reverted {
    pub const fn ready(&self) -> &Ready {
        &self.ready
    }
}

impl EditorController {
    /// Правки, которые помнит история, от старой к новой.
    pub fn past(&self) -> impl DoubleEndedIterator<Item = PastEdit<'_>> {
        self.history.past()
    }

    /// Работа автора `whose`, которую отменяет `by`. `None` — такой в документе уже нет: её отменили сами или забыли.
    pub fn work_of(&self, whose: Author, what: Unwanted, by: Author) -> Option<Reverting> {
        let edits = self.history.standing_of(whose, what);
        if edits.is_empty() {
            return None;
        }
        Some(Reverting {
            whose,
            edits,
            stand: self.standpoint(by, self.revision())?,
        })
    }

    /// Выпускает подготовленную отмену. Отказ — документ тем временем ушёл вперёд, и готовить надо заново. Стоит она особняком: среди отменённого могло быть и принятие
    /// чужой работы, а за ним следят по версии этой записи.
    pub fn release_revert(
        &mut self,
        reverted: Reverted,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        let Reverted { ready, edits } = reverted;
        if !edits.iter().all(|edit| self.history.is_standing(*edit)) {
            self.leave(ready);
            return Err(Outdated);
        }
        self.finish_typing_by(signature.author);
        let outcome = self.release(ready, &signature.clone().standing_alone())?;
        // Обратить их второй раз нечем: документа с ними больше нет.
        self.history.give_up(&edits);
        Ok(outcome)
    }
}

impl Reverting {
    /// Версия, поверх которой отмена легла бы.
    pub const fn revision(&self) -> DocumentRevision {
        self.stand.revision()
    }

    /// Ответы служб, по которым правки сводят с документом.
    pub const fn knowledge(&self) -> &Knowledge {
        &self.stand.knowledge
    }

    /// Документ до отмены.
    pub const fn current(&self) -> &Project {
        self.stand.current()
    }

    /// Версии, которыми правки вышли, от последней к первой.
    pub fn published(&self) -> impl Iterator<Item = DocumentRevision> {
        self.edits.iter().map(Reversal::published)
    }

    /// Имена правок, которые отменят, от последней к первой.
    pub fn operations(&self) -> impl Iterator<Item = &Operation> {
        self.edits.iter().filter_map(Reversal::operation)
    }

    /// Считает, каким документ станет без этой работы.
    pub fn prepare(&self) -> Result<Reverted, Box<Conflict>> {
        labour::note();
        let mut document = self.stand.current().clone();
        for edit in &self.edits {
            document = self.without(edit, &document)?;
        }
        if let Err(cause) = ensure_sound(&document, self.stand.current()) {
            // Каждый шаг слияния правила уже сверил, и сюда не доходят. Молчать о таком всё равно нельзя.
            debug_assert!(false, "отмена сломала документ: {cause:?}");
        }
        let prepared = Prepared::joined(document, DocumentChange::WorkReverted);
        let place = self.edits.first().map_or(Place::MAIN, |edit| edit.place);
        Ok(Reverted {
            ready: self.stand.joined(prepared, place),
            edits: self.edits.iter().map(|edit| edit.entry).collect(),
        })
    }

    /// Документ без одной правки.
    fn without(&self, edit: &Reversal, document: &Project) -> Result<Project, Box<Conflict>> {
        let [from, to] = edit.ends();
        let conflict = |contested| {
            Box::new(Conflict {
                base: from.clone(),
                current: self.stand.current().clone(),
                proposed: to.clone(),
                contested,
            })
        };
        let own = to.claims_since(from);
        // Записи помнят не с начала. Задело ли забытое эту правку, выяснили, пока оно ещё было известно.
        let mut contested: Vec<Contested> = edit.settled.clone();
        for version in self.stand.records().foreign(edit.published(), self.whose) {
            let written = version.claims().by_object();
            note_contested(&mut contested, &own, (version, &written));
        }
        if !contested.is_empty() {
            contested.sort_by_key(|one| one.proposed);
            return Err(conflict(contested));
        }
        if document.is_same(from) {
            return Ok(to.clone().numbered_like(document));
        }
        let sides = Sides {
            base: from,
            ours: document,
            theirs: to,
        };
        sides.merge(&self.stand.knowledge).map_err(|disputes| {
            let contested = disputes.iter().map(|dispute| {
                let written = match self.stand.records().last_write(dispute.ours) {
                    LastWrite::Known(write) => Some(write),
                    LastWrite::NotSince(_) => None,
                };
                Contested::of(dispute, written)
            });
            conflict(contested.collect())
        })
    }
}
