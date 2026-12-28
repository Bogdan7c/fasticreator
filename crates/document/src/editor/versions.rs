//! Записи: какая версия документа, чья и чем именно отличается от прошлой.
//!
//! По ним отвечают, писал ли кто-то другой в ту же часть документа после версии, которую клиент видел. Равенство значений
//! запись не отменяет: увели и вернули — всё равно писали. Поэтому отмена и повтор — такие же версии, как правка.
//!
//! Что версия заняла, считают, только когда об этом спросили, и один раз: у окна с единственным автором спрашивать некому, и
//! правка за это не платит. Помнят ограниченно. О забытом отвечают «не знаю», а не «не писали»; отмена об этом не спотыкается:
//! прежде чем забыть версию, её сверяют с каждым шагом, который ещё можно отменить.
use super::{
    author::{Author, Operation, Signature},
    outcome::DocumentRevision,
    weights::{Memory, Weighed, Weights},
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

    pub(super) const fn revision(&self) -> DocumentRevision {
        self.revision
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

/// Версии от старой к новой.
///
/// Пока документ правит одно окно, спросить о них некому, и помнят только нынешнюю: снимок держала бы лишь эта память, а
/// история его уже отпустила. Прежние версии копят с той минуты, как подключился кто-то ещё.
#[derive(Debug)]
pub(super) struct Versions {
    /// Документ, от которого помнят, и его версия.
    ground: Project,
    since: DocumentRevision,
    /// `None` — правит одно окно.
    kept: Option<Kept>,
    /// Последняя версия каждого автора: её помнят и тогда, когда сами версии забыты.
    last_of: BTreeMap<Author, DocumentRevision>,
}

#[derive(Debug)]
struct Kept {
    list: VecDeque<Arc<Version>>,
    weights: Weights,
    /// Спрашивать о прежних версиях больше некому. Забывают их по одной, поэтому это состояние длится.
    is_closing: bool,
}

impl Versions {
    pub(super) fn new(document: &Project, revision: DocumentRevision) -> Self {
        Self {
            ground: document.clone(),
            since: revision,
            kept: None,
            last_of: BTreeMap::new(),
        }
    }

    /// С нынешней версии начинают помнить каждую. Сколько она весит, скажут позже: [`Self::weights_mut`].
    pub(super) fn keep(&mut self) {
        let ground = &self.ground;
        let kept = self.kept.get_or_insert_with(|| Kept {
            list: VecDeque::new(),
            weights: Weights::unweighed(ground),
            is_closing: false,
        });
        kept.is_closing = false;
    }

    /// Помнить прежние версии больше не для кого: их забудут по одной.
    pub(super) const fn close(&mut self) {
        if let Some(kept) = &mut self.kept {
            kept.is_closing = true;
        }
    }

    /// Прежние версии доживают последнее.
    pub(super) fn is_closing(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.is_closing)
    }

    pub(super) fn weights(&self) -> Option<&Weights> {
        self.kept.as_ref().map(|kept| &kept.weights)
    }

    pub(super) fn weights_mut(&mut self) -> Option<&mut Weights> {
        self.kept.as_mut().map(|kept| &mut kept.weights)
    }

    /// Самая старая из версий, которые ещё помнят.
    pub(super) fn oldest(&self) -> Option<&Arc<Version>> {
        self.list().next()
    }

    pub(super) fn push(&mut self, version: Version, memory: &mut Memory) {
        self.last_of.insert(version.author(), version.revision);
        match &mut self.kept {
            Some(kept) => {
                kept.weights.push(memory, &version.before, &version.after);
                kept.list.push_back(Arc::new(version));
            }
            None => {
                self.since = version.revision;
                self.ground = version.after;
            }
        }
    }

    /// Состояния, которые помнят версии, по порядку.
    #[cfg(test)]
    pub(super) fn remembered(&self) -> Vec<&Project> {
        let first = self.kept.iter().map(|kept| kept.weights.first());
        let versions = self.list().flat_map(|one| [&one.before, &one.after]);
        first.chain(versions).collect()
    }

    /// Помнят ли версии для кого-то, кроме окна.
    pub(super) fn is_kept(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| !kept.is_closing)
    }

    /// Сколько прежних версий помнят.
    pub(super) fn count(&self) -> usize {
        self.kept.as_ref().map_or(0, |kept| kept.list.len())
    }

    /// Забывает самую старую. Что она записала, ещё может понадобиться отмене, поэтому её отдают истории.
    pub(super) fn forget_oldest(&mut self, memory: &mut Memory) -> Option<Arc<Version>> {
        let kept = self.kept.as_mut()?;
        let oldest = kept.list.pop_front()?;
        kept.weights.pop_front(memory, &oldest.after);
        self.since = oldest.revision;
        self.ground = oldest.after.clone();
        Some(oldest)
    }

    /// Снова правит одно окно. Все прежние версии к этому времени забыты, а `first` — та, что осталась.
    pub(super) fn stop_keeping(&mut self, memory: &mut Memory, first: &Weighed) {
        if let Some(kept) = self.kept.take() {
            kept.weights.release(memory, first);
        }
    }

    fn list(&self) -> impl Iterator<Item = &Arc<Version>> {
        self.kept.iter().flat_map(|kept| &kept.list)
    }

    pub(super) fn records(&self) -> Records {
        Records {
            since: self.since,
            versions: self.list().cloned().collect(),
        }
    }

    /// Документ версии `revision`. `None` — её уже не помнят или такой не было.
    pub(super) fn recall(&self, revision: DocumentRevision) -> Option<Recalled> {
        let document = if revision == self.since {
            &self.ground
        } else {
            &self.list().find(|one| one.revision == revision)?.after
        };
        Some(Recalled {
            document: document.clone(),
            records: self.records(),
        })
    }

    pub(super) const fn since(&self) -> DocumentRevision {
        self.since
    }

    /// Последняя версия, которую выпустил этот автор.
    pub(super) fn last_of(&self, author: Author) -> Option<DocumentRevision> {
        self.last_of.get(&author).copied()
    }

    /// Правил ли документ после `revision` кто-то, кроме `author`. Ответ точный, даже если сами версии забыты.
    pub(super) fn has_foreign_after(&self, revision: DocumentRevision, author: Author) -> bool {
        let mut others = self.last_of.iter();
        others.any(|(other, last)| *other != author && *last > revision)
    }
}
