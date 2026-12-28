//! Снимки, которые держат рядом с историей ради её же правок: их не видно ни в шагах, ни в версиях, а память у прошлого одна.
//!
//! Ими владеет тот, кто ведёт несколько документов сразу: у него отмена одной правки меняет и то, что лежит рядом с документом.
//! Взвешивают такие снимки заранее, вне замка, а здесь только прибавляют к общему счёту и вычитают из него.
use super::{controller::EditorController, outcome::DocumentRevision};
use crate::model::{project::Project, weight::Own};

/// Что держат рядом с одной правкой.
#[derive(Debug, Clone, Default)]
pub struct Beside(pub(super) Own);

impl Beside {
    /// `kept` держат, а `known` остаётся в памяти и без того: считают только то, чем первый от него отличается. Это обход
    /// документа.
    #[must_use]
    pub fn of(kept: &Project, known: &Project) -> Self {
        if kept.is_same(known) {
            return Self::default();
        }
        Self(kept.weight_apart(known))
    }

    /// Теперь на той же правке держится и это.
    pub fn absorb(&mut self, other: Self) {
        self.0.bytes += other.0.bytes;
        self.0.parts.extend(other.0.parts);
    }
}

impl EditorController {
    /// Рядом с правкой, вышедшей версией `of`, держат ещё и это. Прошлое от этого тяжелее, и лишнее забудут раньше.
    pub fn hold_beside(&mut self, of: DocumentRevision, what: &Beside) {
        self.memory.gain(&what.0);
        self.history
            .weigh_beside(of, |bytes| bytes + what.0.whole());
    }

    /// Больше не держат. Отпускают ровно то, что держали.
    pub fn let_go_beside(&mut self, of: DocumentRevision, what: &Beside) {
        self.memory.lose(&what.0);
        self.history
            .weigh_beside(of, |bytes| bytes.saturating_sub(what.0.whole()));
    }
}
