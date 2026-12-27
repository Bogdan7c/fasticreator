//! Записи: какая версия документа, чья и чем именно отличается от прошлой.
//!
//! По ним отвечают, писал ли кто-то другой в ту же часть документа после версии, которую клиент видел. Равенство значений
//! запись не отменяет: увели и вернули — всё равно писали. Поэтому отмена и повтор — такие же версии, как правка.
//!
//! Что версия заняла, считают, только когда об этом спросили, и один раз: у окна с единственным автором спрашивать некому, и
//! правка за это не платит. Помнят ограниченно. О забытом отвечают «не знаю», а не «не писали».
use super::{
    author::{Author, Operation, Signature},
    history::HistoryLimits,
    outcome::DocumentRevision,
    weights::Weights,
};
use crate::model::{
    dispute::{Claim, Claims, Unit},
    project::Project,
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, OnceLock},
};

/// Выпущенная версия документа.
#[derive(Debug)]
pub(super) struct Version {
    revision: DocumentRevision,
    signature: Signature,
    before: Project,
    after: Project,
    claims: OnceLock<Claims>,
}

impl Version {
    pub(super) fn new(
        revision: DocumentRevision,
        signature: Signature,
        [before, after]: [Project; 2],
    ) -> Self {
        Self {
            revision,
            signature,
            before,
            after,
            claims: OnceLock::new(),
        }
    }

    /// То же, когда занятое уже посчитали по дороге.
    pub(super) fn claiming(self, claims: Option<Claims>) -> Self {
        Self {
            claims: claims.map_or_else(OnceLock::new, OnceLock::from),
            ..self
        }
    }

    /// Что эта версия заняла: и записанное, и то, на что оно опирается.
    pub(super) fn claims(&self) -> &Claims {
        self.claims
            .get_or_init(|| self.after.claims_since(&self.before))
    }

    pub(super) const fn author(&self) -> Author {
        self.signature.author
    }

    pub(super) fn write(&self) -> Write {
        Write {
            revision: self.revision,
            author: self.signature.author,
            operation: self.signature.operation.clone(),
        }
    }
}

/// Кто и какой версией записал часть документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub revision: DocumentRevision,
    pub author: Author,
    pub operation: Option<Operation>,
}

/// Последняя запись в часть документа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastWrite {
    Known(Write),
    /// С этой версии записи помнят, и никто сюда не писал. Что было до неё — неизвестно.
    NotSince(DocumentRevision),
}

/// Последние выпущенные версии. Копия стоит нескольких указателей: с нею уходят из-под замка и спрашивают там.
#[derive(Debug, Clone)]
pub struct Records {
    /// Самая старая версия, после которой помнят всё.
    since: DocumentRevision,
    versions: Vec<Arc<Version>>,
}

impl Records {
    pub const fn since(&self) -> DocumentRevision {
        self.since
    }

    /// Версии, которые ещё помнят, от старой к новой.
    pub fn revisions(&self) -> impl DoubleEndedIterator<Item = DocumentRevision> {
        let known = self.versions.iter().map(|version| version.revision);
        std::iter::once(self.since).chain(known)
    }

    /// Каждая версия, которую ещё помнят, от старой к новой: кто её выпустил, какой операцией и что в ней занял.
    pub fn written(&self) -> impl DoubleEndedIterator<Item = (Write, &Claims)> {
        let versions = self.versions.iter();
        versions.map(|version| (version.write(), version.claims()))
    }

    /// Кто записал часть `unit` последним, в том числе отменой и повтором. Создать или убрать объект — тоже записать в
    /// каждую его часть.
    pub fn last_write(&self, unit: Unit) -> LastWrite {
        let read = Claim::reading(unit);
        let mut recent = self.versions.iter().rev();
        let found = recent.find(|version| version.claims().iter().any(|one| one.disputes(&read)));
        found.map_or(LastWrite::NotSince(self.since), |version| {
            LastWrite::Known(version.write())
        })
    }

    /// Версии после `revision`, которые выпустил не `author`.
    pub(super) fn foreign(
        &self,
        revision: DocumentRevision,
        author: Author,
    ) -> impl Iterator<Item = &Version> {
        let later = self.versions.iter().map(Arc::as_ref);
        later.filter(move |one| one.revision > revision && one.author() != author)
    }
}

/// Документ, каким он был в версии, и записи после неё.
pub(super) struct Recalled {
    pub(super) document: Project,
    pub(super) records: Records,
}

/// Версии от старой к новой. Ограничены теми же пределами, что и история, но считаются отдельно: чужие отмены не вправе
/// вытеснить из неё шаги человека.
#[derive(Debug)]
pub(super) struct Versions {
    /// Документ, от которого помнят, и его версия.
    ground: Project,
    since: DocumentRevision,
    list: VecDeque<Arc<Version>>,
    /// Последняя версия каждого автора: её помнят и тогда, когда сами версии забыты.
    last_of: BTreeMap<Author, DocumentRevision>,
    limits: HistoryLimits,
    weights: Weights,
}

impl Versions {
    pub(super) fn new(
        document: &Project,
        revision: DocumentRevision,
        limits: HistoryLimits,
    ) -> Self {
        Self {
            ground: document.clone(),
            since: revision,
            list: VecDeque::new(),
            last_of: BTreeMap::new(),
            limits,
            weights: Weights::of(document),
        }
    }

    pub(super) fn push(&mut self, version: Version) {
        self.last_of.insert(version.author(), version.revision);
        self.weights.push(&version.before, &version.after);
        self.list.push_back(Arc::new(version));
        while self.list.len() >= self.limits.states.get()
            || (self.weights.bytes() > self.limits.bytes && self.list.len() > 1)
        {
            let Some(oldest) = self.list.pop_front() else {
                break;
            };
            self.weights.pop_front(&oldest.after);
            self.since = oldest.revision;
            self.ground = oldest.after.clone();
        }
    }

    pub(super) fn records(&self) -> Records {
        Records {
            since: self.since,
            versions: self.list.iter().cloned().collect(),
        }
    }

    /// Документ версии `revision`. `None` — её уже не помнят или такой не было.
    pub(super) fn recall(&self, revision: DocumentRevision) -> Option<Recalled> {
        let document = if revision == self.since {
            &self.ground
        } else {
            let mut known = self.list.iter();
            &known.find(|one| one.revision == revision)?.after
        };
        Some(Recalled {
            document: document.clone(),
            records: self.records(),
        })
    }

    /// Правил ли документ после `revision` кто-то, кроме `author`. Ответ точный, даже если сами версии забыты.
    pub(super) fn has_foreign_after(&self, revision: DocumentRevision, author: Author) -> bool {
        let mut others = self.last_of.iter();
        others.any(|(other, last)| *other != author && *last > revision)
    }
}
