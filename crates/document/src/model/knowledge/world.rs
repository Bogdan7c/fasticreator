//! Тела открытого монтажа: для какого документа их считали и что из этого вправе взять клип.
use super::{
    Knowledge,
    asking::{Question, Reading, Told},
};
use crate::model::{
    ear::HeardSounds, ids::ClipId, physics::Bodies, project::Project, steadiness::SteadyPictures,
    time::Time,
};
use std::{fmt, sync::Arc};

/// Посчитанный мир вместе с тем, из чего он сделан.
pub(super) struct KnownWorld {
    pub(super) made_of: Project,
    /// Предметы отпускают там, куда их привели звук и выправленный кадр.
    pub(super) steady: SteadyPictures,
    pub(super) heard: HeardSounds,
    /// `None` — в этом монтаже никто не падает.
    pub(super) bodies: Option<Arc<dyn Bodies>>,
}

impl KnownWorld {
    /// Об этом ли документе и о тех ли остальных ответах. Снимки делят неизменённое, поэтому почти всегда сверяют
    /// указатели.
    pub(super) fn answers_about(&self, document: &Project, now: &Knowledge) -> bool {
        self.steady == *now.steady_pictures()
            && self.heard == *now.heard()
            && self.made_of.open_sequence() == document.open_sequence()
            && self.made_of == *document
    }
}

/// Тела, какими их вправе видеть клип.
#[derive(Clone, Default)]
pub struct SeenBodies {
    pub(super) world: Option<Arc<KnownWorld>>,
    pub(super) reading: Reading,
}

impl SeenBodies {
    /// Тела целиком — для рисования, оно читает их в видеопамяти само.
    pub fn stage(&self) -> Option<&Arc<dyn Bodies>> {
        self.world.as_ref()?.bodies.as_ref()
    }

    /// Ответ о клипе `clip` в момент `at`. `None` — он ни с кем не падает или ответа ещё нет.
    pub(in crate::model) fn ask<T>(
        &self,
        (clip, at): (ClipId, Time),
        question: impl FnOnce(&dyn Bodies) -> Told<T>,
    ) -> Option<T> {
        let told = match &self.world {
            Some(world) => world.bodies.as_deref().map_or(Told::Exact(None), question),
            None => Told::NotReady,
        };
        let seen = self.reading.admit(told, || Question::Fall { clip, at });
        seen.take()
    }
}

/// Клип не становится другим от того, посчитали его падение или ещё нет.
impl PartialEq for SeenBodies {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Тела приходят и уходят, а описание клипа входит в имя закреплённой физики. Слово менять нельзя: с другим готовые
/// расчёты рядом с проектами перестали бы находиться.
impl fmt::Debug for SeenBodies {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BodyBoard")
    }
}
