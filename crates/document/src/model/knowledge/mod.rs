//! Посчитанное о документе: где тела, куда стабилизация сдвигает кадр, что слышно в файлах.
//!
//! Это не часть документа: в файл не идёт, при сравнении не считается, правкой не становится. Службы отдают сюда
//! ответы, а чтение и команды получают набор явно. Набор неизменяем: новый ответ — новый набор со следующей версией,
//! а прежний остаётся у того, кто его держит, каким был.
//!
//! Каждый ответ помнит свой вопрос. Окну, пока точного ответа нет, годится прошлый; правке, которую подтверждают, —
//! только окончательный, см. [`Knowledge::for_command`].
mod asking;
mod hearing;
mod joining;
#[cfg(any(test, feature = "test-support"))]
mod telling;
mod world;

pub(in crate::model) use joining::Joining;

pub use asking::{Question, Seen, Told};
pub use world::SeenBodies;

use super::{
    ear::HeardSounds,
    physics::Bodies,
    project::{Layouts, Place, Project, Sighted},
    steadiness::SteadyPictures,
};
use asking::{Reading, Unanswered};
use hearing::Hearings;
use std::sync::Arc;
use world::{KnownWorld, SeenWorld, Worlds};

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
    hearings: Hearings,
    worlds: Worlds,
    /// Посчитанного здесь нет: это готовые места клипов, которым ни один ответ не нужен.
    layouts: Layouts,
    /// Взгляды клипов, уже собранные по этим ответам.
    sighted: Sighted,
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

    /// Клипы, уже разложенные по другому кадру.
    pub(in crate::model) const fn layouts(&self) -> &Layouts {
        &self.layouts
    }

    /// Взгляды клипов, уже собранные для показа. `None` — набор для правки: её документ меняется на ходу, и помнить о нём нечего.
    pub(in crate::model) fn sighted(&self) -> Option<&Sighted> {
        matches!(self.reading, Reading::AsShown).then_some(&self.sighted)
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
            hearings: Hearings::default(),
            ..self.clone()
        }
    }

    /// `bodies` посчитаны для чтения `made_of`. `None` — в нём никто не падает. Ответы о других местах документа
    /// остаются.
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
            worlds: self.worlds.with(world),
            ..self.clone()
        }
    }

    /// Забывает тела мест, за которыми больше никто не следит: каждый мир держит видеопамять.
    #[must_use]
    pub fn watching_only(&self, places: &[Place]) -> Self {
        Self {
            worlds: self.worlds.only_of(places),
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

    /// Тот же набор для того, кому падение ни к чему: все стоят там, откуда их отпустили. Так меряют содержимое отдельно
    /// от монтажа, где оно падает, и место вещи в другом формате.
    #[must_use]
    pub fn without_bodies(&self) -> Self {
        Self {
            worlds: Worlds::Released,
            ..self.clone()
        }
    }

    /// Тела чтения `document`. `None` — в нём никто не падает или их ещё не считали.
    pub fn bodies_of(&self, document: &Project) -> Option<&Arc<dyn Bodies>> {
        self.worlds.of(document.place())?.bodies.as_ref()
    }

    /// Набор для правки документа, которую подтверждают. Прошлый ответ ей не годится: вопрос, оставшийся без
    /// окончательного, набор запоминает, см. [`Self::unanswered`].
    ///
    /// Тела сверяют один раз, с документом до правки: о её последствиях физику ещё не спрашивали.
    #[must_use]
    pub fn for_command(&self, document: &Project) -> Self {
        Self {
            worlds: self.worlds.exactly_of(document, self),
            // Клипы, которым раздали прошлое, о нехватке ответа не скажут.
            hearings: Hearings::default(),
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

    /// Спрашивала ли правка расчёты хоть о чём-нибудь. Набор для показа этого не помнит.
    pub(crate) fn was_asked(&self) -> bool {
        match &self.reading {
            Reading::AsShown => false,
            Reading::Final(log) => log.was_asked(),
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

    /// Тела, о которых вправе спросить клип документа `document`.
    pub(in crate::model) fn seen_bodies(&self, document: &Project) -> SeenBodies {
        let world = match self.worlds.of(document.place()) {
            Some(world) => SeenWorld::Known(Arc::clone(world)),
            None if matches!(self.worlds, Worlds::Released) => SeenWorld::Released,
            None => SeenWorld::NotReady,
        };
        SeenBodies {
            world,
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
