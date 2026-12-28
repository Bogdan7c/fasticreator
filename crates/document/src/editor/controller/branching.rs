//! Ветка проекта: ещё один документ, выросший из этого.
//!
//! У каждой ветки свой владелец: своя история, версии, жесты и сохранность. Общие у них неизменённые части документа, счёт
//! номеров объектов, счёт версий и ответы служб, с которыми ветка начиналась.
use super::{EditorController, opening::tidied};
use crate::{
    editor::{
        chores::{Leftovers, Turn},
        history::{History, HistoryLimits},
        outcome::{DocumentRevision, Revisions},
        savepoint::{DocumentOrigin, SavePoint},
        versions::Versions,
        weights::Memory,
    },
    model::{knowledge::Knowledge, project::Project},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::SystemTime,
};

/// Всё, из чего вырастет ветка. Копия стоит нескольких указателей: её забирают из-под замка.
#[derive(Debug, Clone)]
pub struct Sprout {
    document: Project,
    revisions: Revisions,
    knowledge: Knowledge,
    limits: HistoryLimits,
}

impl EditorController {
    /// Документ с версией `revision`. `None` — такой уже не помнят.
    ///
    /// Версии хранят, только пока к проекту подключён кто-то чужой, а историю — всегда: у человека за своим столом прежние
    /// версии лежат в ней.
    pub fn document_at(&self, revision: DocumentRevision) -> Option<Project> {
        if revision == self.revision {
            return Some(self.confirmed.clone());
        }
        let recalled = self.versions.recall(revision);
        let recalled = recalled.map(|recalled| recalled.document);
        recalled.or_else(|| self.history.document_at(revision).cloned())
    }

    /// Начало ветки от версии `revision`. `None` — такой уже не помнят.
    pub fn sprout(&self, revision: DocumentRevision) -> Option<Sprout> {
        Some(self.sprout_from(self.document_at(revision)?))
    }

    /// То же от документа, который лежит в файле рядом с этим.
    pub fn sprout_from(&self, document: Project) -> Sprout {
        Sprout {
            document,
            revisions: self.revisions.clone(),
            knowledge: self.knowledge.clone(),
            limits: self.history.limits(),
        }
    }

    /// Меняет предел прошлого. Лишнее забудут потом, по одному делу за раз.
    pub const fn set_history_limits(&mut self, limits: HistoryLimits) {
        self.history.set_limits(limits);
    }
}

impl Sprout {
    /// Приводит в порядок документ ветки, прочитанный из файла, — так же, как главный ([`Opening::of`](super::Opening::of)).
    #[must_use]
    pub fn tidied(document: Project) -> Project {
        let origin = DocumentOrigin::File {
            written_at: None,
            identity: None,
        };
        tidied(document, origin)
    }

    /// То же для начала ветки, но дорожек с него не убирают: пустая в нём помнит, какой была дорожка, которая осталась у обеих
    /// сторон. Без неё снятое в ветке соло выглядело бы включённым рукой.
    #[must_use]
    pub fn tidied_base(document: Project) -> Project {
        tidied(document, DocumentOrigin::New)
    }

    pub const fn document(&self) -> &Project {
        &self.document
    }

    /// Владелец нового документа. Первая его версия — новый номер: той же самой, что была у родителя, она не называется.
    ///
    /// Сколько весит документ, скажет первое же дело ([`EditorController::next_chore`]).
    #[must_use]
    pub fn grow(self) -> EditorController {
        let savepoint = SavePoint::new(&self.document);
        self.grow_with(savepoint)
    }

    /// То же, когда ветку прочитали из файла: такая, какая она сейчас, она в нём уже лежит.
    #[must_use]
    pub fn grow_from_file(self, written_at: Option<SystemTime>) -> EditorController {
        let savepoint = SavePoint::from_file(&self.document, written_at);
        self.grow_with(savepoint)
    }

    fn grow_with(self, savepoint: SavePoint) -> EditorController {
        let Self {
            document,
            revisions,
            knowledge,
            limits,
        } = self;
        let revision = revisions.next();
        EditorController {
            history: History::unweighed(&document, limits),
            versions: Versions::new(&document, revision),
            memory: Memory::default(),
            savepoint,
            confirmed: document,
            revision,
            revisions,
            gestures: BTreeMap::new(),
            gestures_begun: 0,
            typing: BTreeSet::new(),
            knowledge,
            identities: None,
            leftovers: Leftovers::default(),
            opened: Turn::default(),
        }
    }
}
