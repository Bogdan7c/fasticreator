//! Посчитанное о документе: где тела, куда стабилизация сдвигает кадр, что слышно в файлах.
//!
//! Это не часть документа: в файл не идёт, при сравнении не считается, правкой не становится. Службы отдают сюда
//! ответы, а чтение и команды получают набор явно. Набор неизменяем: новый ответ — новый набор со следующей версией,
//! а прежний остаётся у того, кто его держит, каким был.
//!
//! Каждый ответ помнит свой вопрос. Окну, пока точного ответа нет, годится прошлый; правке, которую подтверждают, —
//! только окончательный, см. [`Knowledge::for_command`].
mod asking;
mod world;

pub use asking::{Question, Seen, Told};
pub use world::SeenBodies;

use super::{ear::HeardSounds, physics::Bodies, project::Project, steadiness::SteadyPictures};
use asking::{Reading, Unanswered};
use std::sync::Arc;
use world::KnownWorld;

/// Версия посчитанного. Со версией документа не связана: ответы приходят, когда готовы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct KnowledgeRevision(u64);

impl KnowledgeRevision {
    pub const fn value(self) -> u64 {
        self.0
    }

    const fn advanced(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Всё, что посчитано к этому времени. Копия стоит нескольких указателей.
#[derive(Clone, Default)]
pub struct Knowledge {
    revision: KnowledgeRevision,
    steady: SteadyPictures,
    heard: HeardSounds,
    /// `None` — физику открытого монтажа ещё никто не считал.
    world: Option<Arc<KnownWorld>>,
    reading: Reading,
}

impl Knowledge {
    /// Растёт с каждым новым ответом. Линия версий одна: её ведёт владелец набора.
    pub const fn revision(&self) -> KnowledgeRevision {
        self.revision
    }

    pub const fn steady_pictures(&self) -> &SteadyPictures {
        &self.steady
    }

    pub const fn heard(&self) -> &HeardSounds {
        &self.heard
    }

    #[must_use]
    pub fn with_steady_pictures(&self, steady: SteadyPictures) -> Self {
        if self.steady == steady {
            return self.clone();
        }
        Self {
            revision: self.revision.advanced(),
            steady,
            ..self.clone()
        }
    }

    #[must_use]
    pub fn with_heard(&self, heard: HeardSounds) -> Self {
        if self.heard == heard {
            return self.clone();
        }
        Self {
            revision: self.revision.advanced(),
            heard,
            ..self.clone()
        }
    }

    /// `bodies` посчитаны для открытого монтажа документа `made_of`. `None` — в нём никто не падает.
    #[must_use]
    pub fn with_bodies(&self, made_of: &Project, bodies: Option<Arc<dyn Bodies>>) -> Self {
        let world = KnownWorld {
            made_of: made_of.clone(),
            steady: self.steady.clone(),
            heard: self.heard.clone(),
            bodies,
        };
        Self {
            revision: self.revision.advanced(),
            world: Some(Arc::new(world)),
            ..self.clone()
        }
    }

    /// Пустой набор для другого проекта. Версии продолжаются: ответы о прежнем не выдать за новые.
    #[must_use]
    pub fn for_another_project(&self) -> Self {
        Self {
            revision: self.revision.advanced(),
            ..Self::default()
        }
    }

    /// То же для содержимого, которое стоит отдельно от открытого монтажа: чужие тела — в чужом монтаже.
    #[must_use]
    pub fn without_bodies(&self) -> Self {
        Self {
            world: None,
            ..self.clone()
        }
    }

    /// Тела открытого монтажа. `None` — в нём никто не падает или их ещё не считали.
    pub fn bodies(&self) -> Option<&Arc<dyn Bodies>> {
        self.world.as_ref()?.bodies.as_ref()
    }

    /// Набор для правки документа, которую подтверждают. Прошлый ответ ей не годится: вопрос, оставшийся без
    /// окончательного, набор запоминает, см. [`Self::unanswered`].
    ///
    /// Тела сверяют один раз, с документом до правки: о её последствиях физику ещё не спрашивали.
    #[must_use]
    pub fn for_command(&self, document: &Project) -> Self {
        let world = self.world.as_ref();
        let world = world.filter(|world| world.answers_about(document, self));
        Self {
            world: world.cloned(),
            reading: Reading::Final(Arc::new(Unanswered::default())),
            ..self.clone()
        }
    }

    /// Вопросы, на которые правке понадобился и не нашёлся окончательный ответ.
    pub fn unanswered(&self) -> Vec<Question> {
        match &self.reading {
            Reading::AsShown => Vec::new(),
            Reading::Final(log) => log.questions(),
        }
    }

    /// Ответ на вопрос `question`, каким его вправе взять тот, для кого этот набор.
    pub(in crate::model) fn admit<T>(
        &self,
        told: Told<T>,
        question: impl FnOnce() -> Question,
    ) -> Seen<T> {
        self.reading.admit(told, question)
    }

    pub(in crate::model) fn seen_bodies(&self) -> SeenBodies {
        SeenBodies {
            world: self.world.clone(),
            reading: self.reading.clone(),
        }
    }
}

/// Документ и то, что о нём посчитано: место клипа на экране зависит от обоих. Читается как сам документ.
#[derive(Debug, Clone, Copy)]
pub struct KnownProject<'a> {
    project: &'a Project,
    knowledge: &'a Knowledge,
}

impl<'a> KnownProject<'a> {
    pub const fn new(project: &'a Project, knowledge: &'a Knowledge) -> Self {
        Self { project, knowledge }
    }

    pub const fn project(&self) -> &'a Project {
        self.project
    }

    pub const fn knowledge(&self) -> &'a Knowledge {
        self.knowledge
    }
}

impl std::ops::Deref for KnownProject<'_> {
    type Target = Project;

    fn deref(&self) -> &Project {
        self.project
    }
}

impl std::fmt::Debug for Knowledge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut words = formatter.debug_struct("Knowledge");
        words.field("revision", &self.revision.0);
        words.finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
